use super::*;
use catalog::{Kind, kind};

impl VSCodeClone {
    fn apply_setting_text(&mut self, id: &str, value: Option<&str>) {
        let lang = self.settings.language().map(str::to_owned);
        let parsed = value.map(|v| catalog::parse(id, v)).transpose();
        match parsed.and_then(|new| {
            self.update_setting(self.settings_scope_workspace, lang.as_deref(), id, new)
        }) {
            Ok(()) => {
                self.settings.error.clear();
                self.settings.drafts.remove(id);
            }
            Err(err) => {
                self.settings.error = err;
            }
        }
    }

    fn edit_setting_json(&mut self, id: &str) {
        if self.settings.is_open() {
            self.close_preferences();
        }
        self.open_settings_json(self.settings_scope_workspace);
        if let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.title == "settings.json")
        {
            let needle = format!("\"{id}\"");
            if let Some(byte) = tab.content.find(&needle) {
                let at = tab.content[..byte].chars().count();
                tab.selection_request = Some((at, at + needle.chars().count()));
                (tab.cursor_line, tab.cursor_col) = line_col_at_char(&tab.content, at);
            }
        }
    }

    pub(super) fn setting_control(
        &mut self,
        ui: &mut Ui,
        control: Rect,
        widget: egui::Id,
        id: &'static str,
        value: &str,
        focus: bool,
    ) {
        let p = ui.painter().clone();
        if focus {
            ui.memory_mut(|m| m.request_focus(widget));
        }
        let active = ui.memory(|m| m.has_focus(widget));
        let keyboard = active
            && self.settings.menu.is_none()
            && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space));
        let border = if active {
            controls::focus_border()
        } else {
            INPUT_BORDER()
        };
        match kind(id) {
            Kind::Toggle(_) => {
                let hit = Rect::from_min_size(control.min, Vec2::new(control.width(), 18.));
                let resp = ui
                    .interact(hit, widget, Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let checked = matches!(value, "true" | "on" | "always");
                let box_rect = Rect::from_min_size(control.min, Vec2::splat(18.));
                p.rect_filled(box_rect, 3, if resp.hovered() { ACTIVE() } else { HOVER() });
                p.rect_stroke(
                    box_rect,
                    3,
                    Stroke::new(1., if active { border } else { mix(BG(), FG(), 0.5) }),
                    StrokeKind::Inside,
                );
                if checked {
                    p.text(
                        box_rect.center(),
                        Align2::CENTER_CENTER,
                        icons::CHECK.to_string(),
                        font(16.),
                        FG_BRIGHT(),
                    );
                }
                if resp.clicked() || keyboard {
                    self.apply_setting_text(id, Some(if checked { "false" } else { "true" }));
                    resp.request_focus();
                    ui.ctx().request_repaint();
                }
            }
            Kind::Select(_) => {
                let rect =
                    Rect::from_min_size(control.min, Vec2::new(control.width().min(320.), 26.));
                let resp = ui
                    .interact(rect, widget, Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                p.rect_filled(rect, 4, ACTIVE());
                p.rect_stroke(
                    rect,
                    4,
                    Stroke::new(
                        1.,
                        if active || resp.hovered() {
                            controls::focus_border()
                        } else {
                            mix(INPUT_BORDER(), FG_DIM(), 0.10)
                        },
                    ),
                    StrokeKind::Inside,
                );
                label(
                    &p,
                    Rect::from_min_max(rect.min + Vec2::X * 7., rect.max - Vec2::X * 22.),
                    value,
                    font(13.),
                    FG(),
                );
                p.text(
                    rect.right_center() - Vec2::X * 12.,
                    Align2::CENTER_CENTER,
                    icons::CHEVRON_DOWN.to_string(),
                    font(14.),
                    FG(),
                );
                if resp.clicked()
                    || keyboard
                    || (active
                        && self.settings.menu.is_none()
                        && ui.input(|i| i.key_pressed(Key::ArrowDown)))
                {
                    self.settings.show(Menu::Options(id), rect.left_bottom());
                    ui.ctx().request_repaint();
                }
            }
            Kind::Number(..) | Kind::Text(_) => {
                let numeric = matches!(kind(id), Kind::Number(..));
                let rect = Rect::from_min_size(
                    control.min,
                    Vec2::new(control.width().min(if numeric { 200. } else { 420. }), 25.),
                );
                if !rect.intersects(ui.clip_rect()) && !active {
                    return;
                }
                p.rect_filled(rect, 4, BG());
                let mut text = self
                    .settings
                    .drafts
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| value.to_owned());
                let bounds = rect.shrink2(Vec2::new(7., 2.));
                let field = ui
                    .scope_builder(
                        UiBuilder::new()
                            .max_rect(bounds)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            ui.set_clip_rect(bounds.intersect(ui.clip_rect()));
                            ui.add(
                                egui::TextEdit::singleline(&mut text)
                                    .id(widget)
                                    .frame(Frame::NONE)
                                    .margin(Margin::ZERO)
                                    .font(font(13.))
                                    .text_color(FG())
                                    .desired_width(bounds.width()),
                            )
                        },
                    )
                    .inner;
                if focus {
                    let mut state =
                        egui::text_edit::TextEditState::load(ui.ctx(), widget).unwrap_or_default();
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(text.chars().count()),
                        )));
                    state.store(ui.ctx(), widget);
                }
                let changed = field.changed();
                if changed {
                    self.settings.drafts.insert(id.into(), text.clone());
                    self.settings.error.clear();
                }
                let invalid =
                    self.settings.drafts.contains_key(id) && catalog::parse(id, &text).is_err();
                p.rect_stroke(
                    rect,
                    4,
                    Stroke::new(
                        1.,
                        if invalid {
                            ERROR()
                        } else if field.has_focus() {
                            controls::focus_border()
                        } else {
                            INPUT_BORDER()
                        },
                    ),
                    StrokeKind::Inside,
                );
                let timestamp = widget.with("last-change");
                let now = ui.input(|i| i.time);
                if changed {
                    ui.data_mut(|d| d.insert_temp(timestamp, now));
                }
                if self.settings.drafts.contains_key(id) {
                    let elapsed = now - ui.data(|d| d.get_temp::<f64>(timestamp)).unwrap_or(now);
                    if field.lost_focus() || self.settings.dismiss || (!invalid && elapsed > 0.45) {
                        self.apply_setting_text(id, Some(&text));
                        ui.data_mut(|d| d.remove::<f64>(timestamp));
                        ui.ctx().request_repaint();
                    } else if !invalid {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(100));
                    }
                }
            }
            Kind::Json => {
                let rect = Rect::from_min_size(control.min, Vec2::new(158., 25.));
                let resp = ui
                    .interact(rect, widget, Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                label(&p, rect, "Edit in settings.json", font(13.), LINK());
                if resp.clicked() || keyboard {
                    self.edit_setting_json(id);
                }
            }
        }
    }

    pub(super) fn draw_settings_menu(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(mut popup) = self.settings.menu.take() else {
            return;
        };
        let themes;
        let icon_themes;
        let mut entries: Vec<(String, &str, &str, bool)> = Vec::new();
        let salt = match popup.menu {
            Menu::Filters => {
                for (title, command) in [
                    ("Modified", "@modified"),
                    ("", "sep"),
                    ("Extension ID…", "@ext:"),
                    ("Feature…", "@feature:"),
                    ("Tag…", "@tag:"),
                    ("Language…", "@lang:"),
                    ("Setting ID…", "@id:"),
                    ("", "sep"),
                    ("Online services", "@tag:usesOnlineServices"),
                ] {
                    let checked = self
                        .settings
                        .query
                        .split_whitespace()
                        .any(|term| term == command);
                    entries.push((
                        format!("{}{title}", if checked { "✓ " } else { "" }),
                        command,
                        "",
                        true,
                    ));
                }
                "settings-filters"
            }
            Menu::Setting(id) => {
                let modified = self
                    .inspect_setting(self.settings_scope_workspace, self.settings.language(), id)
                    .1;
                for (title, command) in [
                    ("Reset Setting", "reset"),
                    ("", "sep"),
                    ("Copy Setting ID", "copy-id"),
                    ("Copy Setting as JSON", "copy-json"),
                    ("", "sep"),
                    ("Edit in settings.json", "json"),
                ] {
                    entries.push((
                        title.to_owned(),
                        command,
                        "",
                        command != "reset" || modified,
                    ));
                }
                "setting-menu"
            }
            Menu::Options(id) => {
                let selected = catalog::display(
                    id,
                    self.inspect_setting(
                        self.settings_scope_workspace,
                        self.settings.language(),
                        id,
                    )
                    .0,
                );
                let names = if matches!(
                    id,
                    "workbench.colorTheme"
                        | "workbench.preferredLightColorTheme"
                        | "workbench.preferredDarkColorTheme"
                ) {
                    themes = theme_choices();
                    themes.iter().map(|c| c.id.as_str()).collect::<Vec<_>>()
                } else if matches!(id, "workbench.iconTheme" | "workbench.productIconTheme") {
                    let which = if id == "workbench.iconTheme" {
                        file_icons::Kind::File
                    } else {
                        file_icons::Kind::Product
                    };
                    icon_themes = self
                        .file_icons
                        .choices(which)
                        .map(|c| c.id.clone())
                        .collect::<Vec<_>>();
                    icon_themes.iter().map(String::as_str).collect()
                } else if let Kind::Select(values) = kind(id) {
                    values.to_vec()
                } else {
                    Vec::new()
                };
                for name in names {
                    entries.push((
                        format!("{}{name}", if name == selected { "✓ " } else { "" }),
                        name,
                        "",
                        true,
                    ));
                }
                "setting-options"
            }
            Menu::Sync => {
                entries.push(("Save Local Backup".into(), "local", "", true));
                entries.push((
                    "Sync Settings to a Secret GitHub Gist…".into(),
                    "push",
                    "",
                    true,
                ));
                entries.push(("Restore Settings from Backup…".into(), "pull", "", true));
                "settings-sync"
            }
        };
        let items = entries
            .iter()
            .map(|(title, key, hint, enabled)| (title.as_str(), *key, *hint, *enabled))
            .collect::<Vec<_>>();
        let opening = std::mem::take(&mut popup.opening);
        let Some(action) = controls::context_menu(ui, rect, popup.origin, salt, &items, opening)
        else {
            self.settings.menu = Some(popup);
            return;
        };
        if !action.is_empty() {
            match popup.menu {
                Menu::Filters => {
                    let mut terms = self
                        .settings
                        .query
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect::<Vec<_>>();
                    if terms.iter().any(|term| term == action) {
                        terms.retain(|term| term != action);
                    } else {
                        terms.push(action.to_owned());
                    }
                    self.settings.query = terms.join(" ");
                    let mut state = egui::text_edit::TextEditState::load(ui.ctx(), search_id())
                        .unwrap_or_default();
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(
                            egui::text::CCursor::new(self.settings.query.chars().count()),
                        )));
                    state.store(ui.ctx(), search_id());
                    ui.memory_mut(|m| m.request_focus(search_id()));
                }
                Menu::Options(id) => self.apply_setting_text(id, Some(action)),
                Menu::Setting(id) => match action {
                    "reset" => self.apply_setting_text(id, None),
                    "copy-id" => ui.ctx().copy_text(id.into()),
                    "copy-json" => {
                        let value = self
                            .inspect_setting(
                                self.settings_scope_workspace,
                                self.settings.language(),
                                id,
                            )
                            .0
                            .cloned()
                            .or_else(|| catalog::parse(id, &catalog::display(id, None)).ok())
                            .unwrap_or(Value::Null);
                        ui.ctx().copy_text(format!("\"{id}\": {value}"));
                    }
                    "json" => self.edit_setting_json(id),
                    _ => {}
                },
                Menu::Sync => {
                    if action == "local" {
                        let result = Self::settings_file()
                            .and_then(|p| p.parent().map(Path::to_path_buf))
                            .ok_or_else(|| "No settings directory.".to_string())
                            .and_then(crate::sync::backup_local);
                        if self.settings.is_open() {
                            self.close_preferences();
                        }
                        self.notify(result.unwrap_or_else(|e| e));
                    } else {
                        if self.settings.is_open() {
                            self.close_preferences();
                        }
                        if action == "push" {
                            self.run_settings_sync_push();
                        } else {
                            self.run_settings_sync_pull();
                        }
                    }
                }
            }
        }
        ui.ctx().request_repaint();
    }
}
