//! The editor group owns its tab strip. Scroll and drag state are keyed by
//! view rather than by the index of a tab (which changes on close or reorder).
use super::*;
use controls::{keycaps, label, styled_label, text_width};

#[derive(Clone, Copy, Default)]
struct Strip {
    offset: f32,
    width: f32,
    active: u64,
}

impl Strip {
    fn arrange(&mut self, active: u64, start: f32, end: f32, width: f32, total: f32, delta: f32) {
        if active != self.active || self.width != width {
            self.offset = self.offset.max(end - width).min(start);
        }
        self.active = active;
        self.width = width;
        self.offset = (self.offset - delta).clamp(0., (total - width).max(0.));
    }
}

#[derive(Copy, Clone, Default, PartialEq, Eq)]
pub(super) enum MarkdownMode {
    #[default]
    Source,
    Preview,
    Side,
}

impl EditorTab {
    fn tab_icon(&self) -> Option<(char, Color32, FontId)> {
        Some(if self.multi_diff.is_some() {
            ('\u{ec23}', FG(), font(16.))
        } else if self.extension_ui.is_some() {
            (icons::EXTENSIONS, FG(), font(14.))
        } else if self.trust_ui {
            (icons::SHIELD, FG_DIM(), font(16.))
        } else if self.markdown_mode != MarkdownMode::Source {
            (icons::PREVIEW, FG(), font(16.))
        } else if self.settings_ui {
            (icons::SETTINGS_GEAR, FG_DIM(), font(16.))
        } else if self.keybindings_ui {
            (icons::KEYBOARD, FG_DIM(), font(16.))
        } else {
            return None;
        })
    }

    pub(super) fn display_title(&self) -> std::borrow::Cow<'_, str> {
        if self.markdown_mode == MarkdownMode::Side {
            let prefix = if self.md.locked {
                "[Preview]"
            } else {
                "Preview"
            };
            format!("{prefix} {}", self.title).into()
        } else {
            self.title.as_str().into()
        }
    }
}

struct TabSlot {
    index: usize,
    rect: Rect,
    badge: String,
    color: Option<Color32>,
    description: String,
}

/// Match the shortest distinguishing suffix for tabs with the same name.
/// Use the user's workspace folder names even when the physical names match.
fn descriptions(scope: &workspace::Scope, tabs: &[EditorTab], format: &str) -> Vec<String> {
    let mut output = vec![String::new(); tabs.len()];
    let mut groups = HashMap::<&str, Vec<usize>>::new();
    for (i, tab) in tabs.iter().enumerate() {
        if tab.path.is_some() && tab.diff_original.is_none() {
            groups.entry(&tab.title).or_default().push(i);
        }
    }
    for group in groups.values() {
        if group.len() == 1 && !matches!(format, "short" | "medium" | "long") {
            continue;
        }
        let parents = group
            .iter()
            .map(|&i| {
                let path = tabs[i].path.as_deref().unwrap();
                let label = if format == "long" {
                    path.to_path_buf()
                } else {
                    scope.label_path(path)
                };
                label.parent().unwrap_or(Path::new("")).to_owned()
            })
            .collect::<Vec<_>>();
        for (n, &index) in group.iter().enumerate() {
            let parent = &parents[n];
            let parts = parent.components().collect::<Vec<_>>();
            let directory = match format {
                "long" | "medium" => parent.clone(),
                "short" => parent.file_name().map(PathBuf::from).unwrap_or_default(),
                _ => {
                    let mut depth = 1;
                    while depth < parts.len() {
                        let end = parts[parts.len() - depth..].iter().collect::<PathBuf>();
                        if parents
                            .iter()
                            .enumerate()
                            .all(|(m, p)| m == n || !p.ends_with(&end))
                        {
                            break;
                        }
                        depth += 1;
                    }
                    parts[parts.len().saturating_sub(depth)..].iter().collect()
                }
            };
            output[index] = if directory.as_os_str().is_empty() && group.len() > 1 {
                ".".to_owned()
            } else {
                directory.to_string_lossy().into_owned()
            };
        }
    }
    output
}

pub(super) fn moved_index(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if index > from && index <= to {
        index - 1
    } else if index < from && index >= to {
        index + 1
    } else {
        index
    }
}

impl VSCodeClone {
    fn tab_icon_space(&self, tab: &EditorTab) -> f32 {
        if !self.custom_setting("workbench.editor.showIcons", true) {
            return 0.;
        }
        if self.file_icons.enabled() || tab.tab_icon().is_some() || tab.welcome {
            20.
        } else {
            0.
        }
    }

    fn markdown_full(&self) -> bool {
        self.tabs
            .get(self.active_tab)
            .is_some_and(|t| t.markdown_mode != MarkdownMode::Source)
    }

    pub(super) fn select_tab(&mut self, index: usize) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        self.editor_focus_request = !tab.welcome && !tab.settings_ui && !tab.keybindings_ui;
        self.terminal_focused = false;
        self.active_tab = index;
        self.record_tab_mru();
    }

    pub(super) fn pin_tab(&mut self, index: usize) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        tab.preview = false;
        tab.pinned = !tab.pinned;
        let target = self.tabs.iter().filter(|t| t.pinned).count();
        self.move_tab(
            index,
            if self.tabs[index].pinned {
                target - 1
            } else {
                target
            },
        );
    }

    fn tab_badge(&self, index: usize) -> (String, Option<Color32>) {
        let tab = &self.tabs[index];
        if tab.read_only && tab.diff_original.is_some() {
            return (
                icons::LOCK.to_string(),
                if tab.title.ends_with("(Deleted)") {
                    Some(ERROR())
                } else {
                    None
                },
            );
        }
        let tab_path = &tab.path;
        let (tab_git_letter, tab_git_color) = tab_path
            .as_ref()
            .filter(|_| self.custom_setting("git.decorations.enabled", true))
            .and_then(|path| self.scm.decoration(path))
            .map_or((None, None), |(c, color)| (Some(c), Some(color)));
        let (tab_problem_count, tab_problem_color) = tab_path
            .as_ref()
            .map(|path| {
                let mut count = 0usize;
                let mut has_error = false;
                let mut has_warn = false;
                for source in [&self.lsp_diagnostics, &self.extension_diagnostics] {
                    if let Some(diagnostics) = source.get(path.as_path()) {
                        for (_, _, _, _, _, severity) in diagnostics {
                            if *severity <= 2 {
                                count += 1;
                            }
                            if *severity == 1 {
                                has_error = true;
                            } else if *severity == 2 {
                                has_warn = true;
                            }
                        }
                    }
                }
                let color = if has_error {
                    Some(Color32::from_rgb(0xf4, 0x87, 0x71))
                } else if has_warn {
                    Some(Color32::from_rgb(0xe2, 0xc0, 0x8d))
                } else {
                    None
                };
                (count, color)
            })
            .unwrap_or((0, None));
        let badge_text = match (tab_problem_count > 0, tab_git_letter) {
            (true, Some(g)) => format!("{}, {}", tab_problem_count.min(99), g),
            (true, None) => format!("{}", tab_problem_count.min(99)),
            (false, Some(g)) => g.to_string(),
            (false, None) => String::new(),
        };
        (badge_text, tab_problem_color.or(tab_git_color))
    }

    pub(super) fn draw_tabs(&mut self, ui: &mut Ui, rect: Rect) -> f32 {
        let mode = self.str_setting("workbench.editor.showTabs", "multiple");
        if self.tabs.is_empty()
            || mode == "none"
            || (self.zen_mode && self.custom_setting("zenMode.hideTabs", true))
        {
            return 0.0;
        }
        self.active_tab = self.active_tab.min(self.tabs.len() - 1);
        let p = ui.painter().clone();
        let bar = Rect::from_min_size(rect.min, Vec2::new(rect.width(), TAB_H));
        let top = CornerRadius {
            nw: 7,
            ne: 7,
            sw: 0,
            se: 0,
        };
        p.rect_filled(bar.shrink2(Vec2::new(1., 0.)), top, tab_bar_bg());
        let markdown = Self::syntax_extension_for(&self.tabs[self.active_tab]) == "md";
        let mut toolbar = vec![
            (icons::ELLIPSIS, "More Actions…", "more"),
            (icons::SPLIT_HORIZONTAL, "Split Editor (Ctrl+\\)", "split"),
        ];
        if self.tabs[self.active_tab].pair.is_some()
            && self.grid.loaded == self.focused_editor_group
        {
            toolbar.push(('\u{ebb6}', "Join Editor in Group", "pair"));
        }
        if self.grid.locked(self.grid.loaded) {
            toolbar.push((icons::LOCK, "Unlock Group", "unlock"));
        }
        let diff = self.diff_actions();
        if !diff.is_empty() {
            toolbar.extend(diff);
        } else if bar.width() >= 220. && self.tabs[self.active_tab].notebook_editor() {
            toolbar.push((
                icons::SETTINGS_GEAR,
                "Customize Notebook Layout",
                "nb-settings",
            ));
        } else if bar.width() >= 220. && self.tabs[self.active_tab].vector() {
            if self.tabs[self.active_tab].image.is_some() {
                toolbar.push(('\u{ea94}', "Open in Text Editor", "image-source"));
            } else {
                toolbar.push((icons::PREVIEW, "Open Image Preview", "image-preview"));
            }
        } else if markdown && self.markdown_full() && bar.width() >= 220. {
            toolbar.push(('\u{eae9}', "Open Source (Ctrl+Shift+V)", "preview"));
        } else if markdown && bar.width() >= 270. {
            toolbar.extend([
                (icons::PREVIEW, "Open Preview (Ctrl+Shift+V)", "preview"),
                (
                    icons::OPEN_PREVIEW,
                    "Open Preview to the Side (Ctrl+K V)",
                    "side",
                ),
            ]);
        }
        if self.grid.split() && self.grid.loaded != self.focused_editor_group {
            toolbar.truncate(1);
        }
        let actions = if bar.width() < 92.
            || self.str_setting("workbench.editor.editorActionsLocation", "default") == "hidden"
        {
            0
        } else if bar.width() < 160. {
            1
        } else {
            toolbar
                .len()
                .min(((bar.width() - 100.) / 26.).floor() as usize)
        };
        let mut port = bar;
        port.max.x -= actions as f32 * 26. + 4.;
        if !port.is_positive() {
            return TAB_H;
        }
        let mut slots = Vec::with_capacity(self.tabs.len());
        let mut x = 0.;
        let mut selected = (0., 0.);
        let descriptions = descriptions(
            &self.scope,
            &self.tabs,
            &self.str_setting("workbench.editor.labelFormat", "default"),
        );
        for (index, description) in descriptions.into_iter().enumerate() {
            let active = self.active_tab == index;
            if mode == "single" && !active {
                continue;
            }
            let tab = &self.tabs[index];
            let (badge, color) = self.tab_badge(index);
            let extra = if badge.is_empty() {
                0.
            } else {
                text_width(&p, &badge, font(11.)).ceil() + 8.
            };
            let detail = if description.is_empty() {
                0.
            } else {
                text_width(&p, &description, font(11.)).ceil() + 6.
            };
            let space = self.tab_icon_space(tab);
            let width = (text_width(&p, &tab.display_title(), font(13.)).ceil()
                + 40.
                + space
                + extra
                + detail)
                .clamp(64. + space, 285.)
                .min(port.width());
            let bounds = Rect::from_min_size(Pos2::new(x, bar.top()), Vec2::new(width, TAB_H));
            if active {
                selected = (x, x + width);
            }
            slots.push(TabSlot {
                index,
                rect: bounds,
                badge,
                color,
                description,
            });
            x += width;
        }
        let strip_id = ui.scope_id().with("tab-strip");
        let mut state = ui
            .data(|d| d.get_temp::<Strip>(strip_id))
            .unwrap_or_default();
        let delta = ui.input(|i| {
            if i.pointer.hover_pos().is_some_and(|pos| port.contains(pos)) {
                i.smooth_scroll_delta.x + i.smooth_scroll_delta.y
            } else {
                0.
            }
        });
        state.arrange(
            self.tabs[self.active_tab].view_id,
            selected.0,
            selected.1,
            port.width(),
            x,
            delta,
        );
        let offset = port.left() - state.offset.round();
        let painter = p.with_clip_rect(ui.clip_rect().intersect(port));
        let mut close = None;
        let mut toggle_pin = None;
        let mut activate = None;
        let mut reorder = None;
        let mut menu = None;
        let mut drag_marker = None;
        for slot in &slots {
            let index = slot.index;
            let tr = slot.rect.translate(Vec2::new(offset, 0.));
            let hit = tr.intersect(port);
            if hit.is_positive() {
                self.grid.drag.tabs.push((self.grid.loaded, index, hit));
            }
            let tab = &self.tabs[index];
            let id = ui.scope_id().with(("tab", tab.view_id));
            if !hit.is_positive() && !ui.ctx().is_being_dragged(id) {
                continue;
            }
            let response = ui.interact(hit, id, Sense::click_and_drag()).on_hover_text(
                tab.path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| tab.title.clone()),
            );
            let active = index == self.active_tab;
            let fg = slot.color.unwrap_or(if active {
                themed("tab.activeForeground", FG_BRIGHT())
            } else {
                themed("tab.inactiveForeground", FG())
            });
            let center_y = tr.center().y;
            let close_rect =
                Rect::from_center_size(Pos2::new(tr.right() - 16., center_y), Vec2::splat(20.));
            let close_response = ui
                .interact(close_rect.intersect(port), id.with("close"), Sense::click())
                .on_hover_text(if tab.pinned {
                    "Unpin (Ctrl+K Shift+Enter)"
                } else {
                    "Close (Ctrl+W)"
                });
            if active {
                let fill = Rect::from_min_max(tr.min + Vec2::splat(1.), tr.max - Vec2::X);
                painter.rect_filled(fill, top, themed("tab.activeBackground", EDITOR_BG()));
            } else if response.hovered() || close_response.hovered() {
                painter.rect_filled(tr.shrink(1.), top, HOVER());
            }
            let icon_pos = Pos2::new(tr.left() + 17., center_y);
            let space = self.tab_icon_space(tab);
            if space > 0. && tab.welcome {
                if let Some(texture) = &self.logo_texture {
                    painter.image(
                        texture.id(),
                        Rect::from_center_size(icon_pos, Vec2::splat(16.)),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                        Color32::WHITE,
                    );
                }
            } else if space > 0. {
                if let Some((icon, color, face)) = tab.tab_icon() {
                    painter.text(
                        icon_pos,
                        Align2::CENTER_CENTER,
                        icon.to_string(),
                        face,
                        color,
                    );
                } else {
                    let lang = tab
                        .language_override
                        .as_deref()
                        .and_then(picker::language_id);
                    self.file_icons.paint_language(
                        &painter,
                        icon_pos,
                        tab.path.as_deref().unwrap_or_else(|| Path::new(&tab.title)),
                        lang.as_deref(),
                        18.,
                    );
                }
            }
            let mut right = close_rect.left() - 2.;
            if !slot.badge.is_empty() && tr.width() > 100. {
                let pos = Pos2::new(right - 4., center_y - 1.);
                painter.text(pos, Align2::RIGHT_CENTER, &slot.badge, font(11.), fg);
                right -= text_width(&p, &slot.badge, font(11.)) + 10.;
            }
            let title = Rect::from_min_max(
                tr.min + Vec2::new(8. + space, -2.),
                Pos2::new(right, tr.bottom() - 2.),
            );
            styled_label(
                &painter,
                title,
                &tab.display_title(),
                font(13.),
                fg,
                tab.replaceable(),
            );
            if !slot.description.is_empty() {
                let mut detail = title;
                detail.min.x += text_width(&p, &tab.display_title(), font(13.)).ceil() + 6.;
                detail.min.y += 2.;
                if detail.is_positive() {
                    label(&painter, detail, &slot.description, font(11.), FG_DIM());
                }
            }
            if tab.dirty() && tab.markdown_mode != MarkdownMode::Side && !close_response.hovered() {
                painter.circle_filled(close_rect.center(), 4., fg);
            } else if tab.pinned || active || response.hovered() || close_response.hovered() {
                if close_response.hovered() {
                    painter.rect_filled(close_rect, 4, ACTIVE());
                }
                let glyph = if tab.pinned {
                    if close_response.hovered() {
                        icons::UNPIN
                    } else {
                        icons::PINNED
                    }
                } else {
                    icons::CLOSE
                };
                painter.text(
                    close_rect.center(),
                    Align2::CENTER_CENTER,
                    glyph.to_string(),
                    font(14.),
                    if active { FG_BRIGHT() } else { FG() },
                );
            }
            if close_response.clicked() {
                if tab.pinned {
                    toggle_pin = Some(index)
                } else {
                    close = Some(index)
                }
            }
            if response.middle_clicked() || close_response.middle_clicked() {
                close = Some(index)
            }
            if response.clicked() || response.double_clicked() {
                activate = Some((index, response.double_clicked()));
            }
            if response.secondary_clicked() || close_response.secondary_clicked() {
                menu = ui
                    .input(|i| i.pointer.interact_pos())
                    .map(|pos| (index, pos));
            }
            let dragging = response.dragged() || response.drag_stopped();
            if dragging {
                self.grid.drag.source = Some(groups::Source::Tab(tab.view_id));
            }
            if dragging
                && slots.len() > 1
                && ui.input(|i| i.pointer.latest_pos().is_some_and(|p| bar.contains(p)))
            {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let local = pos.x - offset;
                    let target = slots
                        .iter()
                        .filter(|s| s.index != index && s.rect.center().x < local)
                        .count();
                    let pins = self.tabs.iter().take_while(|t| t.pinned).count();
                    let target = if tab.pinned {
                        target.min(pins.saturating_sub(1))
                    } else {
                        target.max(pins)
                    };
                    let at = if target <= index {
                        slots[target].rect.left()
                    } else {
                        slots[target].rect.right()
                    };
                    drag_marker = Some(at + offset);
                    if response.drag_stopped() {
                        reorder = Some((index, target));
                    } else if x > port.width() {
                        if pos.x < port.left() + 18. {
                            state.offset -= 8.;
                            ui.ctx().request_repaint();
                        } else if pos.x > port.right() - 18. {
                            state.offset += 8.;
                            ui.ctx().request_repaint();
                        }
                    }
                }
            }
        }
        if let Some(mark) = drag_marker {
            vline(&painter, port, mark, ACCENT());
        }
        if x > port.width() && ui.rect_contains_pointer(port) {
            let ratio = port.width() / x;
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(port.left() + state.offset * ratio, port.bottom() - 3.),
                    Vec2::new(ratio * port.width(), 3.),
                ),
                0,
                mix(BG(), FG(), 0.45),
            );
        }
        ui.data_mut(|d| d.insert_temp(strip_id, state));
        if let Some((index, keep)) = activate {
            if keep {
                self.tabs[index].preview = false;
            }
            self.select_tab(index);
        }
        if let Some((from, to)) = reorder {
            self.move_tab(from, to);
        }
        if let Some(index) = toggle_pin {
            self.pin_tab(index);
        }
        if let Some((index, pos)) = menu {
            self.open_tab_menu(ui.ctx(), index, pos, false);
        }
        if let Some(index) = close {
            self.close_tab(index);
        }
        if self.tabs.is_empty() {
            return 0.;
        }
        for (i, (glyph, tooltip, action)) in toolbar.into_iter().take(actions).enumerate() {
            let r = Rect::from_center_size(
                Pos2::new(bar.right() - 16. - i as f32 * 26., bar.center().y),
                Vec2::splat(23.),
            );
            let response = ui
                .interact(r, ui.scope_id().with(("editor-action", i)), Sense::click())
                .on_hover_text(tooltip);
            Self::paint_hover(ui, &response, r, 4, 0x18);
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                glyph.to_string(),
                font(16.),
                if response.hovered() { FG() } else { FG_DIM() },
            );
            if response.clicked() {
                match action {
                    "more" => self.open_tab_menu(ui.ctx(), self.active_tab, r.right_bottom(), true),
                    "split" => self.split_active_editor(),
                    "pair" => self.pair_action("pair-join"),
                    "unlock" => self.grid.toggle_lock(self.grid.loaded),
                    "nb-settings" => {
                        if let Some(view) = self.tabs[self.active_tab].notebook.as_mut() {
                            view.show_settings(r.left_bottom());
                        }
                    }
                    "image-source" => self.image_mode(false),
                    "image-preview" => self.image_mode(true),
                    "preview" => self.toggle_markdown_preview(false),
                    "side" => self.toggle_markdown_preview(true),
                    name if name.starts_with("multi-") => self.multi_diff_action(name),
                    _ => self.diff_action(action),
                }
            }
        }
        TAB_H
    }

    pub(super) fn draw_breadcrumbs(&mut self, ui: &mut Ui, area: Rect) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        let md = Self::syntax_extension_for(tab) == "md";
        let mut port = area;
        let mut action = false;
        if (md || tab.can_show_image() || tab.has_notebook_path()) && area.width() > 285. {
            let title = if tab.notebook_editor() {
                "Jupyter Notebook"
            } else if self.markdown_full() {
                "Markdown Preview"
            } else if tab.image.is_some() {
                "Image Preview"
            } else {
                "Text Editor"
            };
            port.max.x -= text_width(&p, title, font(11.)).ceil() + 28.;
            let button = Rect::from_min_max(Pos2::new(port.right(), area.top()), area.max);
            let resp = Self::hover_response(ui, button, "markdown-view")
                .on_hover_text(format!("Editor: {title}"));
            Self::paint_hover(ui, &resp, button, 3, 0x16);
            p.text(
                button.right_center() - Vec2::new(19., 2.),
                Align2::RIGHT_CENTER,
                title,
                font(11.),
                FG_DIM(),
            );
            p.text(
                button.right_center() - Vec2::new(11., 0.),
                Align2::CENTER_CENTER,
                icons::CHEVRON_DOWN.to_string(),
                font(12.),
                FG_DIM(),
            );
            action = resp.clicked();
        }
        let painter = p.with_clip_rect(port.intersect(ui.clip_rect()));
        let mut folders = Vec::new();
        if self.str_setting("breadcrumbs.filePath", "on") == "on" {
            if let Some(parent) = tab.path.as_deref().and_then(Path::parent) {
                let root = self.scope.root(parent);
                let mut prefix = root.map(Path::to_owned).unwrap_or_default();
                if let Some(root) = root
                    && self.scope.multi()
                    && let Some(folder) = self.scope.folders.iter().find(|f| f.path == root)
                {
                    folders.push((
                        folder.name.clone(),
                        folder.path.clone(),
                        text_width(&p, &folder.name, font(13.)) + 16.,
                    ));
                }
                for part in self.scope.relative(parent).components() {
                    prefix.push(part);
                    if matches!(part, std::path::Component::RootDir) {
                        continue;
                    }
                    let name = part.as_os_str().to_string_lossy();
                    let width = text_width(&p, &name, font(13.)) + 16.;
                    folders.push((name.into_owned(), prefix.clone(), width));
                }
            }
        }
        let title = if tab.diff_original.is_some() {
            tab.path
                .as_deref()
                .and_then(Path::file_name)
                .and_then(|s| s.to_str())
                .unwrap_or(&tab.title)
        } else {
            &tab.title
        };
        let icon_space =
            if self.file_icons.enabled() && self.custom_setting("breadcrumbs.icons", true) {
                21.
            } else {
                0.
            };
        let file_w = text_width(&p, title, font(13.)).ceil() + icon_space;
        let mut directory = None;
        let mut x = port.left() + 17.;
        let mut quick = None;
        let mut total = folders.iter().map(|item| item.2).sum::<f32>();
        for (index, (name, path, w)) in folders.iter().enumerate() {
            let show = x + total + file_w + 12. <= port.right();
            total -= w;
            if !show {
                continue;
            }
            let hit = Rect::from_min_size(Pos2::new(x, area.top()), Vec2::new(*w, area.height()));
            let resp = ui.interact(
                hit,
                ui.scope_id().with(("crumb-folder", index)),
                Sense::click(),
            );
            Self::paint_hover(ui, &resp, hit, 3, 0x12);
            painter.text(
                hit.left_center() - Vec2::Y,
                Align2::LEFT_CENTER,
                name,
                font(13.),
                FG_DIM(),
            );
            painter.text(
                hit.right_center() - Vec2::new(8., 0.),
                Align2::CENTER_CENTER,
                icons::CHEVRON_RIGHT.to_string(),
                font(11.),
                FG_DIM(),
            );
            if resp.clicked() {
                directory = Some((hit.left_bottom(), path.clone()));
            }
            x += w;
        }
        let fh = Rect::from_min_size(Pos2::new(x, area.top()), Vec2::new(file_w, area.height()))
            .intersect(port);
        let file = Self::hover_response(ui, fh, "breadcrumb-file");
        Self::paint_hover(ui, &file, fh, 3, 0x14);
        if icon_space > 0. {
            self.file_icons.paint(
                &painter,
                fh.left_center() + Vec2::new(9., 0.),
                tab.path.as_deref().unwrap_or_else(|| Path::new(title)),
                18.,
            );
        }
        label(
            &painter,
            Rect::from_min_max(
                fh.min + Vec2::new(icon_space, -2.),
                fh.max + Vec2::new(2., -2.),
            ),
            title,
            font(13.),
            FG_DIM(),
        );
        let open_siblings = file.clicked().then(|| (fh.left_bottom(), tab.path.clone()));
        x += file_w;
        let mut choose_cell = None;
        if tab.notebook_editor() {
            if let Some(book) = tab
                .notebook
                .as_deref()
                .filter(|_| self.str_setting("breadcrumbs.symbolPath", "on") != "off")
            {
                for (index, name, lang) in book.crumbs() {
                    if x + 32. > port.right() {
                        break;
                    }
                    let icon = self.custom_setting("breadcrumbs.icons", true);
                    let inset = if icon { 36. } else { 16. };
                    let width = (inset + text_width(&painter, &name, font(13.)).ceil())
                        .min(port.right() - x);
                    let r = Rect::from_min_size(
                        Pos2::new(x, port.top()),
                        Vec2::new(width, port.height()),
                    );
                    let resp =
                        ui.interact(r, ui.scope_id().with(("nb-crumb", index)), Sense::click());
                    Self::paint_hover(ui, &resp, r, 3, 0x12);
                    painter.text(
                        r.left_center() + Vec2::X * 8.,
                        Align2::CENTER_CENTER,
                        icons::CHEVRON_RIGHT.to_string(),
                        font(12.),
                        FG_DIM(),
                    );
                    if icon {
                        let pos = r.left_center() + Vec2::X * 22.;
                        if lang == "markdown" {
                            painter.text(
                                pos,
                                Align2::CENTER_CENTER,
                                icons::MARKDOWN.to_string(),
                                font(14.),
                                FG_DIM(),
                            );
                        } else {
                            self.file_icons.paint_language(
                                &painter,
                                pos,
                                Path::new("cell"),
                                Some(&lang),
                                17.,
                            );
                        }
                    }
                    label(
                        &painter,
                        Rect::from_min_max(r.min + Vec2::new(inset, -2.), r.max - Vec2::Y * 2.),
                        &name,
                        font(13.),
                        FG_DIM(),
                    );
                    if resp.clicked() {
                        choose_cell = Some(index);
                    }
                    x += width;
                }
            }
        } else if !tab.comparison()
            && tab.markdown_mode == MarkdownMode::Source
            && tab.image.is_none()
            && self.str_setting("breadcrumbs.symbolPath", "on") != "off"
            && x + 28. < port.right()
        {
            let mut chain = Vec::new();
            if let Some(symbols) = tab
                .path
                .as_ref()
                .and_then(|path| self.lsp_symbols.get(path))
            {
                for (line, name, kind, depth) in symbols {
                    if *line > tab.cursor_line {
                        break;
                    }
                    chain.truncate(*depth);
                    chain.push((name.clone(), *kind));
                }
            }
            if chain.is_empty() {
                if md {
                    if let Some(heading) = tab
                        .content
                        .lines()
                        .take(tab.cursor_line + 1)
                        .filter(|s| s.trim_start().starts_with('#'))
                        .last()
                    {
                        chain.push((heading.trim().to_owned(), 15));
                    }
                } else if let Some(symbol) = tab
                    .content
                    .lines()
                    .nth(tab.cursor_line)
                    .and_then(|line| picker::declaration(line, false))
                {
                    chain.push(symbol);
                } else if let Some(sym) = fallback_symbol_at(&tab.content, tab.cursor_line) {
                    chain.push((sym, 12));
                }
            }
            for (index, (name, kind)) in chain.iter().enumerate() {
                if x + 28. > port.right() {
                    break;
                }
                let show_icon = self.custom_setting("breadcrumbs.icons", true);
                let left = if show_icon { 35. } else { 17. };
                let w = (text_width(&p, name, font(13.)) + left + 1.).min(port.right() - x);
                let hit =
                    Rect::from_min_size(Pos2::new(x, area.top()), Vec2::new(w, area.height()));
                let resp = ui.interact(
                    hit,
                    ui.scope_id().with(("crumb-symbol", index)),
                    Sense::click(),
                );
                Self::paint_hover(ui, &resp, hit, 3, 0x12);
                painter.text(
                    hit.left_center() + Vec2::new(8., 0.),
                    Align2::CENTER_CENTER,
                    icons::CHEVRON_RIGHT.to_string(),
                    font(12.),
                    FG_DIM(),
                );
                if show_icon {
                    let icon = picker::symbol_icon(*kind);
                    painter.text(
                        hit.left_center() + Vec2::new(23., 0.),
                        Align2::CENTER_CENTER,
                        icon.to_string(),
                        font(14.),
                        if md {
                            FG()
                        } else if matches!(*kind, 13 | 14) {
                            SYN_PROPERTY()
                        } else {
                            SYN_FUNCTION()
                        },
                    );
                }
                label(
                    &painter,
                    Rect::from_min_max(hit.min + Vec2::new(left, -2.), hit.max - Vec2::Y * 2.),
                    name,
                    font(13.),
                    FG_DIM(),
                );
                if resp.clicked() {
                    quick = Some("@");
                }
                x += w;
            }
        }
        if let Some(index) = choose_cell {
            self.book_action(ui.ctx(), "nb-goto", Some(index));
        }
        if let Some((pos, path)) = directory {
            self.open_breadcrumb_menu(ui.ctx(), pos, &path);
        }
        if let Some((pos, Some(path))) = open_siblings {
            self.open_breadcrumb_menu(ui.ctx(), pos, &path);
        }
        if let Some(prefix) = quick {
            self.show_picker(prefix);
        }
        if action {
            self.show_document_picker(picker::DocumentPicker::ReopenEditor);
            self.mark_popup_open(ui.ctx());
        }
    }

    pub(super) fn draw_empty_editor(&mut self, ui: &mut Ui, rect: Rect) {
        if !self.custom_setting("workbench.tips.enabled", true) {
            return;
        }
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let center = rect.center();
        let size = (rect.height() - 140.)
            .min(rect.width() - 60.)
            .clamp(0., 255.);
        let hints = !self.grid.split() && rect.width() >= 232. && rect.height() >= 140.;
        let size = if self.grid.split() {
            (rect.width() * 0.5).min(rect.height() * 0.5).min(256.)
        } else {
            size
        };
        if size >= 72. {
            let center = center - Vec2::new(0., if hints { 54. } else { 0. });
            let dark = EDITOR_BG().r() < 130;
            let logo = if dark {
                mix(EDITOR_BG(), Color32::BLACK, 0.36)
            } else {
                mix(EDITOR_BG(), Color32::BLACK, 0.065)
            };
            let logo = if dark && self.grid.split() {
                mix(EDITOR_BG(), Color32::BLACK, 0.21)
            } else {
                logo
            };
            if self.watermark_texture.is_none() {
                if let Ok(icon) = image::load_from_memory(include_bytes!("../../assets/code.png")) {
                    let thumb = icon.thumbnail(360, 360).to_rgba8();
                    let pixels = thumb
                        .pixels()
                        .map(|px| Color32::from_white_alpha(px[3]))
                        .collect();
                    self.watermark_texture = Some(ui.ctx().load_texture(
                        "empty-editor-mark",
                        egui::ColorImage::new(
                            [thumb.width() as usize, thumb.height() as usize],
                            pixels,
                        ),
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
            if let Some(handle) = &self.watermark_texture {
                let uv = Rect::from_min_max(Pos2::new(0.0625, 0.064), Pos2::new(0.9375, 0.936));
                p.image(
                    handle.id(),
                    Rect::from_center_size(
                        center + Vec2::new(3., 0.),
                        Vec2::new(size * 0.98, size),
                    ),
                    uv,
                    logo,
                );
            }
        }
        if !hints {
            return;
        }
        let width = rect.width().min(335.) - 31.;
        let show_keys = width >= 300.;
        let left = center.x - if show_keys { width / 2. } else { 80. };
        let y = if size >= 72. {
            center.y + size / 2. - 16.
        } else {
            center.y - 28.
        };
        for (i, (glyph, title, keys)) in [
            (icons::CHAT_SPARKLE, "Open Chat", "Ctrl+Alt+I"),
            (icons::MENU, "Show All Commands", "Ctrl+Shift+P"),
            (icons::TERMINAL, "Toggle Terminal", "Ctrl+\u{60}"),
        ]
        .into_iter()
        .enumerate()
        {
            let row = Rect::from_min_size(
                Pos2::new(left, y + i as f32 * 28. - 13.),
                Vec2::new(width, 26.),
            );
            let response = ui
                .interact(
                    row.intersect(rect),
                    ui.scope_id().with(("hint", i)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let color = if response.hovered() { LINK() } else { FG() };
            p.text(
                row.left_center() + Vec2::new(8., 0.),
                Align2::CENTER_CENTER,
                glyph.to_string(),
                font(16.),
                if response.hovered() { LINK() } else { FG_DIM() },
            );
            p.text(
                row.left_center() + Vec2::new(24., -1.),
                Align2::LEFT_CENTER,
                title,
                font(13.),
                color,
            );
            if show_keys {
                keycaps(&p, row.right_center(), keys, FG());
            }
            if response.clicked() {
                match i {
                    0 => self.focus_chat(),
                    1 => self.show_picker(">"),
                    _ => self.toggle_terminal_panel(ui.ctx()),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolling_reveals_active_tab_without_eating_wheel_input() {
        let mut strip = Strip::default();
        strip.arrange(3, 200., 310., 150., 400., 0.);
        assert_eq!(strip.offset, 160.);
        strip.arrange(3, 200., 310., 150., 400., 70.);
        assert_eq!(strip.offset, 90.);
        strip.arrange(3, 200., 310., 100., 400., 0.);
        assert_eq!(strip.offset, 200.);
        strip.arrange(1, 0., 90., 100., 400., 0.);
        assert_eq!(strip.offset, 0.);
    }

    #[test]
    fn duplicate_labels_use_the_shortest_distinct_parent() {
        let tabs = [
            "app/client/src/index.ts",
            "app/server/src/index.ts",
            "app/README.md",
            "app/docs/index.ts",
        ]
        .map(|s| {
            let mut tab = EditorTab::untitled(1);
            let path = PathBuf::from(s);
            tab.title = path.file_name().unwrap().to_string_lossy().into_owned();
            tab.path = Some(path);
            tab
        });
        let output = descriptions(&workspace::Scope::default(), &tabs, "default");
        assert_eq!(Path::new(&output[0]), Path::new("client/src"));
        assert_eq!(Path::new(&output[1]), Path::new("server/src"));
        assert_eq!(output[2], "");
        assert_eq!(output[3], "docs");
    }

    #[test]
    fn moving_a_tab_preserves_every_other_tab_identity() {
        for from in 0..6 {
            for to in 0..6 {
                let mut order = (0..6).collect::<Vec<_>>();
                order.remove(from);
                order.insert(to, from);
                for (idx, old) in order.iter().enumerate() {
                    assert_eq!(moved_index(*old, from, to), idx);
                }
            }
        }
    }
}
