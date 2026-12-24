use super::view::rect;
use super::*;
use controls::{label, text_width, tool_button};

#[derive(Clone)]
pub(in crate::app) struct Editor {
    pub(super) card: Card,
    page: usize,
    pub(super) feature: String,
    pub(super) offset: f32,
    pub(super) nav_offset: f32,
    side_offset: f32,
    content: [markdown::State; 2],
    pub(super) feature_cache: Option<Arc<Vec<features::Section>>>,
}

#[derive(Default)]
pub(super) struct Info {
    pub readme: String,
    pub changes: String,
    pub manifest: Arc<Value>,
    pub root: Option<PathBuf>,
    pub error: Option<String>,
}
impl Info {
    fn load(card: Card) -> Result<Self, String> {
        let (manifest, readme, changes, root) = match &card.source {
            Source::Local(local) => (
                local.manifest.clone(),
                local.readme(false),
                local.readme(true),
                Some(local.root.clone()),
            ),
            Source::Registry(item) => {
                let release = registry::details(&item.id, &item.version)?;
                let manifest = release
                    .text("manifest")
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .filter(|m| extensions::identity(m).as_ref() == Some(&card.id))
                    .unwrap_or_default();
                (
                    Arc::new(manifest),
                    release.text("readme"),
                    release.text("changelog"),
                    None,
                )
            }
            Source::Builtin(..) => {
                let mut readme = format!("# {}\n\n{}", card.title, card.description);
                if card.id == "vscode.theme-defaults" {
                    readme.push_str("\n\n## Color themes\n\n");
                    for choice in theme_choices().iter().filter(|c| c.owner.is_none()) {
                        let theme = &choice.label;
                        readme.push_str(&format!("- {theme}\n"));
                    }
                }
                if card.id == "vscode.markdown-language-features" {
                    readme.push_str("\n\n## Preview\n\nUse **Ctrl+Shift+V** to switch views. Use **Ctrl+K V** for a side preview.")
                }
                (Arc::new(Value::Null), Some(readme), None, None)
            }
        };
        Ok(Self {
            manifest,
            readme: readme
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("# {}\n\n{}", card.title, card.description)),
            changes: changes.unwrap_or_default(),
            root,
            error: None,
        })
    }
}
impl VSCodeClone {
    pub(super) fn open_extension(&mut self, ctx: &egui::Context, card: Card, keep: bool) {
        self.gallery.selected = Some(card.id.clone());
        self.gallery.suggestions.clear();
        if let Some(index) = self.tabs.iter().position(|tab| {
            tab.extension_ui
                .as_ref()
                .is_some_and(|t| t.card.id == card.id)
        }) {
            if keep {
                self.tabs[index].preview = false
            }
            self.select_tab(index);
        } else {
            let mut tab = EditorTab::untitled(0);
            tab.title = format!("Extension: {}", card.title);
            tab.read_only = true;
            tab.preview = !keep && self.custom_setting("workbench.editor.enablePreview", true);
            tab.extension_ui = Some(Box::new(Editor {
                card,
                page: 0,
                feature: String::new(),
                offset: 0.,
                nav_offset: 0.,
                side_offset: 0.,
                content: Default::default(),
                feature_cache: None,
            }));
            let index = if tab.preview
                && let Some(i) = self.tabs.iter().position(EditorTab::replaceable)
            {
                self.tabs[i] = tab;
                i
            } else {
                self.tabs.push(tab);
                self.tabs.len() - 1
            };
            self.select_tab(index);
        }
        self.editor_focused = false;
        self.editor_focus_request = keep;
        self.find.visible = false;
        ctx.request_repaint();
    }
    pub(super) fn poll_extension_documents(&mut self) {
        let mut done = vec![];
        self.gallery.documents.retain(|key, rx| {
            if let Some(result) = receive(rx) {
                let info = result.unwrap_or_else(|e| Info {
                    error: Some(e),
                    ..Default::default()
                });
                done.push((key.clone(), Arc::new(info)));
                false
            } else {
                true
            }
        });
        if self.gallery.detail.len() > 64 {
            let in_use: HashSet<_> = self
                .tabs
                .iter()
                .chain(self.grid.other_tabs())
                .filter_map(|t| t.extension_ui.as_ref().map(|t| t.card.key()))
                .collect();
            self.gallery.detail.retain(|id, _| in_use.contains(id));
        }
        self.gallery.detail.extend(done);
    }
}
fn action_button(ui: &mut Ui, area: Rect, caption: &str, primary: bool, enabled: bool) -> bool {
    let r = ui.interact(
        area,
        ui.scope_id().with(("extension-action", caption)),
        Sense::click(),
    );
    let p = ui.painter();
    let hover = r.hovered() && enabled;
    p.rect_filled(
        area,
        4,
        if primary {
            if hover { BUTTON_HOVER() } else { BUTTON() }
        } else if hover {
            HOVER()
        } else {
            EDITOR_BG()
        },
    );
    if !primary {
        p.rect_stroke(area, 4, Stroke::new(1., INPUT_BORDER()), StrokeKind::Inside);
    }
    p.text(
        area.center(),
        Align2::CENTER_CENTER,
        caption,
        font(12.),
        if !enabled {
            FG_DIM()
        } else if primary {
            Color32::WHITE
        } else {
            FG()
        },
    );
    enabled && r.clicked()
}

impl VSCodeClone {
    fn package_header(&mut self, ui: &mut Ui, area: Rect, card: &Card) -> f32 {
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        let compact = area.width() < 546.;
        let tiny = area.width() < 340.;
        let icon = if compact { 64. } else { 126. };
        let left = area.left() + if compact { 16. } else { 41. };
        let top = area.top() + if compact { 14. } else { 18. };
        let x = if tiny {
            left
        } else {
            left + icon + if compact { 15. } else { 29. }
        };
        let width = (area.right() - x - if compact { 15. } else { 30. }).max(1.);
        if !tiny {
            self.gallery
                .icons
                .paint(&p, rect(left, top + 3., icon, icon), card, false);
        }
        label(
            &p,
            rect(x, top, width, 33.),
            &card.title,
            bold(if compact { 21. } else { 26. }),
            FG(),
        );
        let mut author = card.publisher.clone();
        if card.verified {
            author.push_str(&format!("  {}", icons::VERIFIED));
        }
        if card.downloads > 0 {
            author.push_str(&format!(
                "   |   \u{ea9a} {}   |   {} {:.1}",
                model::downloads(card.downloads),
                icons::STAR_FULL,
                card.rating
            ));
        }
        let author_rect = rect(x, top + 34., width, 25.);
        label(&p, author_rect, &author, font(14.), FG());
        if !card.builtin()
            && ui
                .interact(
                    author_rect,
                    ui.scope_id().with("publisher-search"),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Show extensions published by this publisher")
                .clicked()
        {
            self.extension_query(ui.ctx(), &card.publisher)
        }
        let x = if compact { left } else { x };
        let width = area.right() - x - 16.;
        label(
            &p,
            rect(x, top + 64., width, 25.),
            &card.description,
            font(14.),
            FG(),
        );
        let mut x = x + 2.;
        let y = top + 98.;
        let installed = self.gallery.installed(&card.id).is_some();
        let enabled = self.extension_enabled(&card.id);
        let busy = self.gallery.busy(&card.id);
        if busy || card.builtin() || !installed {
            if card.builtin() && card.has_icons(file_icons::Kind::File) {
                if action_button(
                    ui,
                    rect(x, y, 138., 24.),
                    "Set File Icon Theme",
                    false,
                    true,
                ) {
                    self.show_icon_themes(file_icons::Kind::File, Some(&card.id))
                }
            } else if card.builtin() {
                label(
                    &p,
                    rect(x, y, width - 4., 24.),
                    "This extension is built into RustCode.",
                    font(12.),
                    FG_DIM(),
                );
            } else if action_button(
                ui,
                rect(x, y, if busy { 93. } else { 65. }, 24.),
                if busy { "Working…" } else { "Install" },
                true,
                !busy,
            ) {
                if matches!(card.source,Source::Local(ref local) if !local.registry) {
                    self.install_from_vsix(ui.ctx());
                } else {
                    self.package_prompt(ui.ctx(), card.clone(), false);
                }
            }
        } else {
            let update = self.gallery.updates.contains_key(&card.id);
            if update && width >= 260. {
                if action_button(ui, rect(x, y, 62., 24.), "Update", true, true) {
                    self.package_prompt(ui.ctx(), card.clone(), false);
                }
                x += 70.;
            }
            if enabled && area.right() - x >= 300. && card.has_themes() {
                if action_button(ui, rect(x, y, 103., 24.), "Set Color Theme", false, true) {
                    self.show_package_themes(&card.id);
                }
                x += 111.;
            }
            for kind in [file_icons::Kind::File, file_icons::Kind::Product] {
                if !enabled || !card.has_icons(kind) {
                    continue;
                }
                let title = format!("Set {}", kind.label());
                let space = text_width(&p, &title, font(12.)).ceil() + 24.;
                if area.right() - x < space + 190. {
                    continue;
                }
                if action_button(ui, rect(x, y, space, 24.), &title, false, true) {
                    self.show_icon_themes(kind, Some(&card.id))
                }
                x += space + 8.;
            }
            let btn = rect(x, y, 73., 24.);
            let resp = ui.interact(btn, ui.scope_id().with("extension-switch"), Sense::click());
            let vertical = x + 52.;
            p.rect_filled(btn, 4, if resp.hovered() { HOVER() } else { EDITOR_BG() });
            p.rect_stroke(btn, 4, Stroke::new(1., INPUT_BORDER()), StrokeKind::Inside);
            p.rect_filled(rect(vertical, y + 4., 1., 16.), 0, INPUT_BORDER());
            p.text(
                Pos2::new(x + 26., y + 12.),
                Align2::CENTER_CENTER,
                if enabled { "Disable" } else { "Enable" },
                font(12.),
                FG(),
            );
            p.text(
                Pos2::new(x + 62., y + 12.),
                Align2::CENTER_CENTER,
                icons::CHEVRON_DOWN.to_string(),
                font(14.),
                FG(),
            );
            if resp.clicked() {
                if resp
                    .interact_pointer_pos()
                    .is_some_and(|pos| pos.x >= vertical)
                {
                    self.extension_menu(
                        ui.ctx(),
                        Pos2::new(vertical, btn.bottom() + 2.),
                        Menu::Enable(card.clone()),
                    );
                } else {
                    self.enable_packages(ui.ctx(), std::slice::from_ref(&card.id), false, !enabled);
                }
            }
            x += 83.;
            if action_button(ui, rect(x, y, 60., 24.), "Uninstall", false, true) {
                self.package_prompt(ui.ctx(), card.clone(), true);
            }
            x += 70.;
            if area.right() - x > 142. {
                let r = rect(x, y + 3., 18., 18.);
                let active = self.gallery.auto.contains(&card.id);
                let online = card.source() == "Open VSX";
                let tip = if online {
                    "Update this extension automatically when checking for updates."
                } else {
                    "Automatic updates are available for packages installed from Open VSX."
                };
                let resp = ui
                    .interact(
                        rect(x, y, 102., 24.),
                        ui.scope_id().with("ext-auto"),
                        Sense::click(),
                    )
                    .on_hover_text(tip);
                p.rect_filled(r, 3, if active { BUTTON() } else { HOVER() });
                p.rect_stroke(
                    r,
                    3,
                    Stroke::new(1., mix(BG(), FG(), 0.5)),
                    StrokeKind::Inside,
                );
                if active {
                    p.text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        icons::CHECK.to_string(),
                        font(15.),
                        Color32::WHITE,
                    );
                }
                p.text(
                    Pos2::new(x + 22., y + 12.),
                    Align2::LEFT_CENTER,
                    "Auto Update",
                    font(12.),
                    FG(),
                );
                if online && resp.clicked() {
                    self.manage_action(ui.ctx(), card.clone(), "auto");
                }
                x += 105.;
            }
            if area.right() - x > 26.
                && tool_button(
                    ui,
                    Pos2::new(x + 11., y + 12.),
                    icons::SETTINGS_GEAR,
                    "Manage",
                    false,
                    true,
                )
            {
                self.extension_menu(ui.ctx(), Pos2::new(x, y + 23.), Menu::Manage(card.clone()))
            }
        }
        if installed && !enabled {
            let label_text = if self.gallery.workspace.get(&card.id) == Some(&false) {
                "This extension is disabled in this workspace."
            } else {
                "This extension is disabled globally."
            };
            label(
                &p,
                rect(
                    if tiny { left } else { left + icon + 29. },
                    y + 26.,
                    width,
                    23.,
                ),
                label_text,
                font(12.),
                FG_DIM(),
            );
            y + 53.
        } else {
            y + 41.
        }
    }

    pub(in crate::app) fn draw_extension_detail_editor(&mut self, ui: &mut Ui, area: Rect) {
        if area.width() < 100. || area.height() < 40. {
            return;
        }
        let index = self.active_tab;
        let Some(mut editor) = self.tabs[index].extension_ui.take() else {
            return;
        };
        if let Some(current) = self.gallery.installed(&editor.card.id).cloned() {
            if current.version != editor.card.version {
                editor.feature_cache = None;
            }
            editor.card = current
        } else if let Some(current) = self
            .gallery
            .remote
            .iter()
            .find(|item| item.id == editor.card.id)
            .cloned()
        {
            editor.card = current;
        }
        let card = editor.card.clone();
        let key = card.key();
        let info = self.gallery.detail.get(&key).cloned();
        if info.is_none() && !self.gallery.documents.contains_key(&key) {
            let item = card.clone();
            self.gallery
                .documents
                .insert(key, task(ui.ctx(), move || Info::load(item)));
        }
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        let top = self.package_header(ui, area, &card);
        let bounds = rect(area.left() + 20., top, area.width() - 40., 40.);
        let mut x = bounds.left() + 20.;
        let mut open = None;
        if area.bottom() >= bounds.bottom() {
            p.rect_filled(
                rect(bounds.left(), bounds.bottom() - 1., bounds.width(), 1.),
                0,
                BORDER(),
            );
            for (i, name) in ["DETAILS", "FEATURES", "CHANGELOG"].iter().enumerate() {
                if i == 2 && !info.as_ref().is_some_and(|d| !d.changes.is_empty()) {
                    continue;
                }
                let w = text_width(&p, name, font(11.)) + 20.;
                let button = rect(x, top, w, 40.);
                if button.right() > area.right() {
                    break;
                }
                let resp = ui.interact(
                    button,
                    ui.scope_id().with(("ext-section", i)),
                    Sense::click(),
                );
                if resp.clicked() {
                    editor.page = i;
                    editor.offset = 0.;
                }
                let active = editor.page == i;
                p.text(
                    button.center(),
                    Align2::CENTER_CENTER,
                    *name,
                    font(11.),
                    if active || resp.hovered() {
                        FG()
                    } else {
                        FG_DIM()
                    },
                );
                if active {
                    p.rect_filled(rect(x, button.bottom() - 1., w, 1.), 0, ACCENT());
                }
                x += w;
            }
            let body =
                Rect::from_min_max(bounds.left_bottom(), area.right_bottom() - Vec2::X * 20.);
            if let Some(info) = info {
                if let Some(message) = &info.error {
                    label(
                        &p,
                        body.shrink(12.).with_max_y(body.top() + 42.),
                        message,
                        font(13.),
                        ERROR(),
                    );
                } else if editor.page == 1 {
                    editor.features(ui, body, &info)
                } else if body.height() > 30. {
                    let mut text = body;
                    if text.width() >= 610. {
                        let side = rect(text.right() - 174., text.top(), 162., text.height());
                        text.max.x = side.left() - 12.;
                        if let Some(category) = editor.sidebar(ui, side, &info) {
                            self.extension_query(ui.ctx(), &format!("@category:\"{category}\""))
                        }
                    }
                    let changes = editor.page == 2;
                    let focused =
                        self.grid.loaded == self.focused_editor_group && self.editor_focus_request;
                    open = editor.content[usize::from(changes)].document(
                        ui,
                        ui.scope_id().with((
                            "extension-document",
                            self.tabs[index].view_id,
                            editor.page,
                        )),
                        text,
                        if changes { &info.changes } else { &info.readme },
                        info.root.as_deref(),
                        focused,
                    );
                    if focused {
                        self.editor_focus_request = false;
                    }
                }
            } else {
                label(
                    &p,
                    rect(body.left() + 18., body.top() + 15., body.width() - 36., 27.),
                    "Loading...",
                    font(13.),
                    FG_DIM(),
                );
            }
        }
        self.tabs[index].extension_ui = Some(editor);
        self.editor_focused = false;
        if let Some(path) = open {
            self.open_file(path);
        }
    }
}
impl Editor {
    fn sidebar(&mut self, ui: &mut Ui, side: Rect, info: &Info) -> Option<String> {
        let p = ui.painter().with_clip_rect(side.intersect(ui.clip_rect()));
        let (x, w) = (side.left(), side.width());
        if ui.rect_contains_pointer(side) {
            self.side_offset = (self.side_offset - ui.input(|i| i.smooth_scroll_delta.y)).max(0.)
        }
        let origin = side.top() - self.side_offset;
        let mut y = origin + 8.;
        let card = &self.card;
        label(
            &p,
            rect(x, y, w, 25.),
            if matches!(card.source, Source::Registry(..)) {
                "Marketplace"
            } else {
                "Installation"
            },
            font(16.),
            FG(),
        );
        y += 34.;
        for (i, (name, value)) in [
            ("Identifier", card.id.as_str()),
            ("Version", card.version.as_str()),
            ("Source", card.source()),
        ]
        .into_iter()
        .enumerate()
        {
            let face = if i == 2 { font(12.) } else { mono(10.5) };
            let text = p.layout(value.to_owned(), face, FG(), w - 76.);
            let h = (text.rows.len() as f32 * 18. + 5.).max(22.);
            if i % 2 == 0 {
                p.rect_filled(rect(x, y, w, h), 0, mix(EDITOR_BG(), FG(), 0.025));
            }
            label(&p, rect(x + 4., y, 66., 22.), name, font(12.), FG());
            let r = rect(x + 72., y, w - 72., h);
            if i != 2
                && r.intersects(side)
                && ui
                    .interact(
                        r.intersect(side),
                        ui.scope_id().with(("ext-value", i)),
                        Sense::click(),
                    )
                    .on_hover_text("Copy")
                    .clicked()
            {
                ui.ctx().copy_text(value.to_string());
            }
            p.galley(r.min + Vec2::Y * 4., text, FG());
            y += h;
        }
        let mut selected = None;
        let categories = if card.categories.is_empty() {
            extensions::strings(&info.manifest["categories"])
        } else {
            card.categories.clone()
        };
        if !categories.is_empty() {
            y += 16.;
            p.rect_filled(rect(x, y, w, 1.), 0, BORDER());
            y += 12.;
            label(&p, rect(x, y, w, 26.), "Categories", font(16.), FG());
            y += 35.;
            let mut start = x;
            for (index, name) in categories.iter().enumerate() {
                let width = (text_width(&p, name, font(12.)) + 10.).min(w);
                if start + width > x + w {
                    start = x;
                    y += 27.;
                }
                let r = rect(start, y, width, 24.);
                if r.intersects(side) {
                    let resp = ui
                        .interact(
                            r.intersect(side),
                            ui.scope_id().with(("ext-category", index)),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    p.rect_stroke(
                        r,
                        2,
                        Stroke::new(
                            1.,
                            if resp.hovered() {
                                FG()
                            } else {
                                mix(BG(), FG(), 0.3)
                            },
                        ),
                        StrokeKind::Inside,
                    );
                    label(&p, r.shrink2(Vec2::new(4., 0.)), name, font(12.), FG());
                    if resp.clicked() {
                        selected = Some(name.clone())
                    }
                }
                start += width + 4.;
            }
            y += 30.;
        }
        controls::scrollbar(
            ui,
            ui.scope_id().with("extension-info-scroll"),
            side,
            y - origin + 10.,
            &mut self.side_offset,
        );
        selected
    }
}
