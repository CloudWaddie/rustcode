//! Welcome and interactive walkthroughs. Each split has its own scroll position and step.
use super::*;
use controls::{label, text_width};

#[derive(Clone, Copy, Default)]
struct Walkthrough {
    section: Option<usize>,
    step: usize,
    done: [u8; 2],
}

struct WelcomeLayout {
    x: f32,
    col: f32,
    across: bool,
    title: bool,
    start_y: f32,
}
impl WelcomeLayout {
    fn measure(rect: Rect) -> Self {
        let across = rect.width() >= 680.;
        let width = if across {
            (rect.width() - 146.).clamp(620., 1040.)
        } else {
            (rect.width() - 48.).clamp(30., 540.)
        };
        let title = rect.height() >= 560. && width >= 304.;
        let start_y = if title {
            if across {
                ((rect.height() - 145.) / 3.).clamp(102., 310.)
            } else {
                ((rect.height() - 500.) / 3.).clamp(104., 190.)
            }
        } else {
            23.
        };
        Self {
            x: (rect.center().x - width / 2.).round(),
            col: if across {
                (width - 50.) / 2. - 16.
            } else {
                width - 16.
            },
            across,
            title,
            start_y: rect.top() + start_y.round(),
        }
    }
}

fn text_link(ui: &mut Ui, at: Pos2, title: &str, id: &str) -> bool {
    let w = text_width(ui.painter(), title, font(13.));
    let bounds = Rect::from_min_size(at - Vec2::Y * 11., Vec2::new(w, 22.));
    let response =
        VSCodeClone::hover_response(ui, bounds, id).on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter()
        .text(at, Align2::LEFT_CENTER, title, font(13.), LINK());
    if response.hovered() || response.has_focus() {
        hline(ui.painter(), bounds, bounds.bottom() - 3., LINK());
    }
    response.clicked()
}

impl VSCodeClone {
    pub(super) fn new_untitled(&mut self) {
        self.untitled_count += 1;
        let mut tab = EditorTab::untitled(self.untitled_count);
        let eol = self.str_setting("files.eol", "auto");
        tab.crlf = matches!(eol.as_str(), "CRLF" | "\r\n") || (cfg!(windows) && eol == "auto");
        tab.encoding = encoding_from_state_name(&self.str_setting("files.encoding", "utf8"))
            .unwrap_or(FileEncoding::Utf8);
        tab.disk_format = (tab.crlf, tab.encoding);
        self.tabs.push(tab);
        self.select_tab(self.tabs.len() - 1);
        self.active_extension_detail = None;
    }

    pub(super) fn show_welcome(&mut self) {
        if let Some(index) = self.tabs.iter().position(|tab| tab.welcome) {
            self.select_tab(index);
        } else {
            self.tabs.push(EditorTab::welcome());
            self.select_tab(self.tabs.len() - 1);
        }
        self.active_extension_detail = None;
        self.welcome_start = Some(None);
    }

    pub(super) fn open_walkthrough_tab(&mut self) {
        self.show_welcome();
        self.welcome_start = Some(Some(0));
    }

    pub(super) fn draw_welcome(&mut self, ui: &mut Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 0, EDITOR_BG());
        let view_id = self.tabs[self.active_tab].view_id;
        let id = ui.scope_id().with(("welcome", view_id));
        let mut guide = ui
            .data_mut(|d| d.get_temp::<Walkthrough>(id))
            .unwrap_or_default();
        if let Some(start) = self.welcome_start.take() {
            guide.section = start;
            guide.step = 0;
        }
        ui.scope_builder(
            UiBuilder::new()
                .id_salt(("welcome-body", view_id))
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(rect));
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .id_salt(("welcome-scroll", guide.section))
                    .show(ui, |ui| {
                        let r = Rect::from_min_size(
                            ui.cursor().min,
                            Vec2::new(ui.available_width(), rect.height()),
                        );
                        let bottom = if let Some(section) = guide.section {
                            self.walkthrough(ui, r, section, &mut guide)
                        } else {
                            self.welcome_home(ui, r, &mut guide)
                        };
                        ui.set_min_height((bottom - r.top()).max(0.));
                    });
            },
        );
        ui.data_mut(|d| d.insert_temp(id, guide));
    }

    fn welcome_home(&mut self, ui: &mut Ui, rect: Rect, guide: &mut Walkthrough) -> f32 {
        let p = ui.painter().clone();
        let WelcomeLayout {
            x,
            col,
            across,
            title,
            start_y: y,
        } = WelcomeLayout::measure(rect);
        let heading = |x, y, s| {
            p.text(Pos2::new(x, y), Align2::LEFT_CENTER, s, bold(18.), FG());
        };
        if title {
            p.text(
                Pos2::new(x, y - 74.),
                Align2::LEFT_CENTER,
                "Visual Studio Code",
                bold(26.),
                FG(),
            );
            p.text(
                Pos2::new(x, y - 41.),
                Align2::LEFT_CENTER,
                "Editing evolved",
                bold(18.),
                FG_DIM(),
            );
        }
        heading(x, y, "Start");
        for (index, (icon, text)) in [
            (icons::NEW_FILE, "New File..."),
            (icons::GO_TO_FILE, "Open File..."),
            (icons::FOLDER_OPENED, "Open Folder..."),
            (icons::REMOTE, "Connect to..."),
        ]
        .into_iter()
        .enumerate()
        {
            let at = Pos2::new(x, y + 32. * (index + 1) as f32);
            let size = (text_width(&p, text, font(13.)) + 36.).min(col);
            let row = Rect::from_min_size(at - Vec2::Y * 15., Vec2::new(size, 30.));
            let resp = ui
                .interact(row, ui.scope_id().with(("start", index)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() || resp.has_focus() {
                p.rect_filled(row, 4, HOVER());
            }
            p.text(
                at + Vec2::new(12., -2.),
                Align2::CENTER_CENTER,
                icon.to_string(),
                font(20.),
                LINK(),
            );
            label(
                &p,
                Rect::from_min_max(row.min + Vec2::X * 30., row.max),
                text,
                font(13.),
                LINK(),
            );
            if resp.clicked() {
                match index {
                    0 => self.show_new_file(),
                    1 => self.open_file_picker(),
                    2 => self.open_folder_picker(),
                    _ => {
                        self.load_ssh_hosts();
                        self.remote_menu_open = true;
                        self.mark_popup_open(ui.ctx());
                    }
                }
            }
        }
        let recent_top = y + 172.;
        heading(x, recent_top, "Recent");
        let mut recent_y = recent_top + 27.;
        let recents: Vec<_> = self
            .recent_workspaces
            .iter()
            .filter(|path| Some(path.as_path()) != self.scope.recent_path())
            .take(5)
            .cloned()
            .collect();
        if recents.is_empty() {
            let mut pos = Pos2::new(x, recent_y);
            for word in [
                "You",
                "have",
                "no",
                "recent",
                "folders,",
                "open a folder",
                "to",
                "start.",
            ] {
                let width = text_width(&p, word, font(13.));
                if pos.x > x && pos.x + width > x + col + 4. {
                    pos.x = x;
                    pos.y += 24.;
                }
                if word == "open a folder" {
                    if text_link(ui, pos, word, "recent-open") {
                        self.open_folder_picker();
                    }
                } else {
                    p.text(pos, Align2::LEFT_CENTER, word, font(13.), FG());
                }
                pos.x += width
                    + if matches!(word, "folders," | "open a folder") {
                        2.
                    } else {
                        4.
                    };
            }
            recent_y = pos.y;
        } else {
            for (i, path) in recents.iter().enumerate() {
                if i > 0 {
                    recent_y += 25.;
                }
                let row = Rect::from_min_size(Pos2::new(x, recent_y - 12.), Vec2::new(col, 24.));
                let resp = ui
                    .interact(row, ui.scope_id().with(("recent", i)), Sense::click())
                    .on_hover_text(path.display().to_string())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    p.rect_filled(row, 3, HOVER());
                }
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let end = x + (text_width(&p, &name, font(13.)) + 2.).min(col * 0.65);
                label(
                    &p,
                    Rect::from_min_max(row.min, Pos2::new(end, row.bottom())),
                    &name,
                    font(13.),
                    LINK(),
                );
                let parent = path.parent().unwrap_or(path).to_string_lossy();
                label(
                    &p,
                    Rect::from_min_max(Pos2::new(end + 7., row.top()), row.max),
                    &parent,
                    font(12.),
                    FG_DIM(),
                );
                if resp.clicked() {
                    if path.is_dir()
                        || (path.is_file()
                            && path.extension().is_some_and(|e| e == "code-workspace"))
                    {
                        self.pending_workspace = Some(path.clone());
                    } else {
                        self.notify(format!(
                            "The folder {} is no longer available.",
                            path.display()
                        ));
                    }
                }
            }
        }
        let wx = if across { x + col + 66. } else { x };
        let wy = if across { y } else { recent_y + 31. };
        heading(wx, wy, "Walkthroughs");
        let mut top = wy + 23.;
        for (index, name) in ["Get started with VS Code", "Learn the Fundamentals"]
            .into_iter()
            .enumerate()
        {
            let sub = if index == 0 {
                Some(p.layout(
                    "Customize your editor, learn the basics, and start coding".to_owned(),
                    font(13.),
                    FG(),
                    (col - 50.).max(10.),
                ))
            } else {
                None
            };
            let height = sub
                .as_ref()
                .map_or(31., |g| 39. + 15. * g.rows.len() as f32);
            let card = Rect::from_min_size(Pos2::new(wx, top), Vec2::new(col, height));
            let resp = ui
                .interact(
                    card,
                    ui.scope_id().with(("walkthrough", index)),
                    Sense::click(),
                )
                .on_hover_text(name)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            p.rect_filled(
                card,
                6,
                if resp.hovered() {
                    mix(WELCOME_CARD(), FG(), 0.1)
                } else {
                    WELCOME_CARD()
                },
            );
            if resp.has_focus() {
                p.rect_stroke(card, 6, Stroke::new(1., ACCENT()), StrokeKind::Inside);
            }
            if let Some(sub) = sub {
                let badge = Rect::from_min_size(card.min, Vec2::splat(20.));
                p.rect_filled(
                    badge,
                    CornerRadius {
                        nw: 6,
                        se: 6,
                        ne: 0,
                        sw: 0,
                    },
                    BUTTON(),
                );
                p.text(
                    badge.center(),
                    Align2::CENTER_CENTER,
                    icons::STAR_FULL.to_string(),
                    font(14.),
                    Color32::WHITE,
                );
                p.with_clip_rect(card)
                    .galley(card.min + Vec2::new(34., 27.), sub, FG());
            } else {
                p.text(
                    card.min + Vec2::new(16., 16.),
                    Align2::CENTER_CENTER,
                    icons::LIGHTBULB.to_string(),
                    font(18.),
                    LINK(),
                );
            }
            label(
                &p,
                Rect::from_min_size(card.min + Vec2::X * 34., Vec2::new(col - 48., 31.)),
                name,
                bold(13.),
                FG(),
            );
            if guide.done[index] != 0 {
                let progress = guide.done[index].count_ones() as f32 / 3.;
                p.rect_filled(
                    Rect::from_min_size(
                        card.left_bottom() - Vec2::Y * 2.,
                        Vec2::new(progress * col, 2.),
                    ),
                    1,
                    ACCENT(),
                );
            }
            if resp.clicked() {
                guide.section = Some(index);
                guide.step = 0;
            }
            top = card.bottom() + 16.;
        }
        let bottom = top.max(recent_y + 20.);
        let mut foot_y = rect.bottom() - 26.;
        let sign_in = self.copilot_config.github_token.is_empty();
        if sign_in {
            foot_y = foot_y.max(bottom + 101.);
            let sign = Rect::from_center_size(
                Pos2::new(rect.center().x, foot_y - 47.),
                Vec2::new(176., 35.),
            );
            let resp = Self::hover_response(ui, sign, "welcome-sign")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            p.rect_filled(
                sign,
                18,
                if resp.hovered() {
                    mix(WELCOME_CARD(), FG(), 0.1)
                } else {
                    WELCOME_CARD()
                },
            );
            p.text(
                sign.left_center() + Vec2::X * 21.,
                Align2::CENTER_CENTER,
                icons::GITHUB_INVERTED.to_string(),
                font(20.),
                LINK(),
            );
            p.text(
                sign.left_center() + Vec2::X * 39.,
                Align2::LEFT_CENTER,
                "Sign in to GitHub",
                bold(13.),
                FG(),
            );
            if resp.clicked() {
                self.start_copilot_sign_in(ui.ctx());
            }
        } else {
            foot_y = foot_y.max(bottom + 34.);
        }
        let pref = "workbench.startupEditor";
        let checked = self.str_setting(pref, "welcomePage") == "welcomePage";
        let caption = "Show welcome page on startup";
        let w = (text_width(&p, caption, font(13.)) + 28.).min(rect.width() - 20.);
        let row = Rect::from_center_size(Pos2::new(rect.center().x, foot_y), Vec2::new(w, 22.));
        let resp = Self::hover_response(ui, row, "welcome-startup")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let check = Rect::from_center_size(row.left_center() + Vec2::X * 9., Vec2::splat(18.));
        p.rect_filled(check, 3, WELCOME_CARD());
        p.rect_stroke(
            check,
            3,
            Stroke::new(
                1.,
                if resp.hovered() || resp.has_focus() {
                    ACCENT()
                } else {
                    FG_DIM()
                },
            ),
            StrokeKind::Inside,
        );
        if checked {
            p.text(
                check.center(),
                Align2::CENTER_CENTER,
                icons::CHECK.to_string(),
                font(16.),
                FG_DIM(),
            );
        }
        label(
            &p,
            Rect::from_min_max(row.min + Vec2::X * 28., row.max),
            caption,
            font(13.),
            FG(),
        );
        if resp.clicked() {
            self.string_settings.insert(
                pref.into(),
                if checked { "none" } else { "welcomePage" }.into(),
            );
            let previous = std::mem::take(&mut self.settings_scope_workspace);
            self.save_user_settings();
            self.settings_scope_workspace = previous;
        }
        foot_y + 26.
    }
    fn walkthrough(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        section: usize,
        guide: &mut Walkthrough,
    ) -> f32 {
        let p = ui.painter().clone();
        let (name, intro, steps) = if section == 0 {
            (
                "Get started with VS Code",
                "Customize your editor, learn the basics, and start coding",
                [
                    (
                        "Use AI features with Copilot",
                        "Use Chat to ask questions about your code, draft a change or explain an error. Choose a model or sign in to get started.",
                        "Open Chat",
                    ),
                    (
                        "Choose your theme",
                        "Preview a color theme with the arrow keys. Press Enter to apply it or Escape to keep your current theme.",
                        "Browse Color Themes",
                    ),
                    (
                        "Tune your editor",
                        "Choose your font and indentation, then try Auto Save or Word Wrap in Settings.",
                        "Open Settings",
                    ),
                ],
            )
        } else {
            (
                "Learn the Fundamentals",
                "Find files, run commands, and make the keyboard work for you.",
                [
                    (
                        "Find a file",
                        "Press Ctrl+P and type part of a file name. Select the matching file with the arrow keys and press Enter.",
                        "Quick Open",
                    ),
                    (
                        "Run commands",
                        "Press Ctrl+Shift+P to find commands. Search by name, then press Enter to run one.",
                        "Command Palette",
                    ),
                    (
                        "Learn a keyboard shortcut",
                        "Search for a command to find its shortcut. Double-click an entry to choose a new keybinding.",
                        "Keyboard Shortcuts",
                    ),
                ],
            )
        };
        let w = (rect.width() - 36.).clamp(96., 500.);
        let left = (rect.center().x - w / 2.).round();
        let mut y = rect.top() + 18.;
        if text_link(
            ui,
            Pos2::new((rect.left() + 14.).min(left), y),
            "← Back",
            "guide-back",
        ) {
            guide.section = None;
        }
        y += 24.;
        for (text, face, fg) in [(name, font(26.), FG()), (intro, font(18.), FG_DIM())] {
            let layout = p.layout(text.into(), face, fg, w - 12.);
            let height = layout.size().y;
            p.galley(Pos2::new(left + 6., y), layout, fg);
            y += height + 24.;
        }
        y += 14.;
        for (i, (title, body, action)) in steps.into_iter().enumerate() {
            let open = i == guide.step;
            let heading = p.layout(
                title.to_owned(),
                bold(13.),
                if open { FG_BRIGHT() } else { FG_DIM() },
                (w - 56.).max(20.),
            );
            let detail = p.layout(body.to_owned(), font(13.), FG(), (w - 56.).max(20.));
            let row_h = heading.size().y + 34.;
            let h = row_h + if open { detail.size().y + 57. } else { 0. };
            let card = Rect::from_min_size(Pos2::new(left, y), Vec2::new(w, h));
            let resp = ui
                .interact(
                    Rect::from_min_size(card.min, Vec2::new(w, row_h)),
                    ui.scope_id().with(("guide-header", i)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                guide.step = if open { usize::MAX } else { i };
            }
            if open {
                p.rect_filled(card, 6, WELCOME_CARD());
                p.rect_stroke(card, 6, Stroke::new(1., INPUT_BORDER()), StrokeKind::Inside);
            } else if resp.hovered() {
                p.rect_filled(card, 6, HOVER());
            }
            let check = card.min + Vec2::new(24., 24.);
            if guide.done[section] & (1 << i) != 0 {
                p.text(
                    check,
                    Align2::CENTER_CENTER,
                    icons::PASS.to_string(),
                    font(16.),
                    LINK(),
                );
            } else {
                p.circle_stroke(
                    check,
                    6.5,
                    Stroke::new(1., if open { LINK() } else { FG_DIM() }),
                );
            }
            p.galley(card.min + Vec2::new(41., 17.), heading, FG());
            if open {
                p.galley(card.min + Vec2::new(41., row_h - 4.), detail, FG());
                let button = Rect::from_min_size(
                    card.left_bottom() + Vec2::new(41., -44.),
                    Vec2::new((text_width(&p, action, font(13.)) + 20.).min(w - 54.), 27.),
                );
                if Self::text_button(ui, button, action, "guide-action", true) {
                    guide.done[section] |= 1 << i;
                    match (section, i) {
                        (0, 0) => self.focus_chat(),
                        (0, 1) => {
                            self.show_picker("");
                            self.theme_picker = true;
                            self.theme_before_picker =
                                crate::theme::current_theme_name("2026 Dark");
                        }
                        (0, 2) => self.open_settings(),
                        (1, 0) => self.show_picker(""),
                        (1, 1) => self.show_picker(">"),
                        _ => self.open_keybindings(),
                    }
                }
            }
            y += h + 2.;
        }
        y += 24.;
        if text_link(ui, Pos2::new(left + 8., y), "✓ Mark Done", "guide-done") {
            guide.done[section] = 7;
            guide.section = None;
        }
        let next = if section == 0 {
            "Next Section →"
        } else {
            "← Previous Section"
        };
        if w < 260. {
            y += 32.;
        }
        if text_link(
            ui,
            Pos2::new(
                (left + w - text_width(&p, next, font(13.)) - 12.).max(left),
                y,
            ),
            next,
            "guide-next",
        ) {
            guide.section = Some(1 - section);
            guide.step = 0;
        }
        y + 32.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn columns_fit_the_editor_and_stack_in_a_split() {
        for width in [200., 340., 450., 630., 680., 786., 1200., 2048.] {
            let rect = Rect::from_min_size(Pos2::new(353., 94.), Vec2::new(width, 773.));
            let layout = WelcomeLayout::measure(rect);
            let last = layout.x + layout.col + if layout.across { layout.col + 66. } else { 0. };
            assert!(last <= rect.right());
            assert!(layout.x >= rect.left());
            assert_eq!(layout.across, width >= 680.);
            if width == 786. {
                assert_eq!((layout.x, layout.col), (426., 279.));
            }
        }
    }
    #[test]
    fn intro_is_omitted_when_there_is_no_room() {
        let layout = WelcomeLayout::measure(Rect::from_min_size(Pos2::ZERO, Vec2::new(346., 532.)));
        assert!(!layout.title);
        assert_eq!(layout.start_y, 23.);
    }
}
