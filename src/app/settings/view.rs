use super::*;
use catalog::{CATEGORIES, COMMON, ITEMS, Item, Kind, kind, subgroup};

fn title_ink() -> Color32 {
    if EDITOR_BG().r() < 80 {
        Color32::WHITE
    } else {
        FG_BRIGHT()
    }
}

fn belongs(item: Item, cat: &str) -> bool {
    if cat == "Commonly Used" {
        COMMON.contains(&item.1)
    } else {
        item.0 == cat
    }
}

fn filtered(query: &str, modified: impl Fn(&str) -> bool) -> Vec<Item> {
    let mut items: Vec<_> = ITEMS
        .iter()
        .copied()
        .filter(|item| catalog::matches_filter(*item, query, modified(item.1)))
        .collect();
    let key = query.to_lowercase().replace([' ', '.', '-'], "");
    if !key.is_empty() {
        items.sort_by_key(|(_, id, label, _)| {
            let short = label
                .rsplit_once(": ")
                .map_or(*label, |(_, name)| name)
                .replace(' ', "")
                .to_lowercase();
            if short == key || id.to_lowercase().replace('.', "") == key {
                0
            } else if short.contains(&key) {
                1
            } else if label.to_lowercase().replace(' ', "").contains(&key) {
                2
            } else {
                3
            }
        });
    }
    items
}

impl VSCodeClone {
    pub(in crate::app) fn draw_settings_editor(&mut self, ui: &mut Ui, rect: Rect) {
        if rect.width() < 145. || rect.height() < 65. {
            return;
        }
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let margin = if rect.width() < 400. { 10. } else { 24. };
        let search = Rect::from_min_size(
            rect.min + Vec2::new(margin, 14.),
            Vec2::new(rect.width() - margin * 2., 26.),
        );
        let header = Rect::from_min_size(
            search.left_bottom() + Vec2::Y * 10.,
            Vec2::new(search.width(), 26.),
        );
        let list = Rect::from_min_max(
            search.left_bottom() + Vec2::Y * 50.,
            rect.max - Vec2::Y * 7.,
        );
        let id = search_id();
        let focus = !ui.is_sizing_pass() && std::mem::take(&mut self.settings.focus);
        let active = ui.memory(|m| m.has_focus(id));
        if active && self.settings.menu.is_none() {
            if ui.input(|i| i.key_pressed(Key::Tab) || i.key_pressed(Key::Enter)) {
                self.settings.remember();
                self.settings.focus_control = true;
                ui.input_mut(|i| {
                    i.events.retain(|e| {
                        !matches!(
                            e,
                            egui::Event::Key {
                                key: Key::Enter | Key::Tab,
                                ..
                            }
                        )
                    })
                });
            } else if ui.input(|i| i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::ArrowDown))
                && !self.settings.history.is_empty()
            {
                let up = ui.input(|i| i.key_pressed(Key::ArrowUp));
                let cursor = if up {
                    Some(
                        self.settings
                            .history_index
                            .map_or(0, |i| i + 1)
                            .min(self.settings.history.len() - 1),
                    )
                } else {
                    self.settings.history_index.and_then(|i| i.checked_sub(1))
                };
                self.settings.history_index = cursor;
                self.settings.query =
                    cursor.map_or_else(String::new, |i| self.settings.history[i].clone());
                self.settings.focus = true;
            }
        }
        let hint = if self.settings.history.is_empty() {
            "Search settings"
        } else {
            "Search settings (⇅ for history)"
        };
        let count_visible = search.width() > 380. && !self.settings.query.is_empty();
        if search_field(
            ui,
            search,
            &mut self.settings.query,
            id,
            hint,
            if count_visible { 172. } else { 48. },
            focus,
            "",
        ) {
            self.settings.history_index = None;
        }
        if tool_button(
            ui,
            search.right_center() - Vec2::X * 35.,
            icons::CLEAR_ALL,
            "Clear Settings Search",
            false,
            !self.settings.query.is_empty(),
        ) {
            self.settings.remember();
            self.settings.query.clear();
            self.settings.focus = true;
        }
        if tool_button(
            ui,
            search.right_center() - Vec2::X * 12.,
            icons::FILTER,
            "Filter Settings",
            matches!(
                self.settings.menu.as_ref().map(|m| m.menu),
                Some(Menu::Filters)
            ),
            true,
        ) {
            self.settings
                .show(Menu::Filters, search.right_bottom() - Vec2::new(250., 2.));
        }
        if self.settings.query != self.settings.previous {
            self.settings.filter_changed();
            ui.ctx().request_repaint();
        }
        let lang = self.settings.language().map(str::to_owned);
        let items = filtered(&self.settings.query, |key| {
            self.inspect_setting(self.settings_scope_workspace, lang.as_deref(), key)
                .1
        });
        if count_visible {
            let n = items.len();
            p.text(
                search.right_center() - Vec2::X * 51.,
                Align2::RIGHT_CENTER,
                format!("{n} Setting{} Found", if n == 1 { "" } else { "s" }),
                font(10.),
                FG_DIM(),
            );
        }
        self.draw_settings_scopes(ui, header);
        if list.is_positive() {
            let show_tree = rect.width() >= 700.;
            let nav_width = if show_tree { 176. } else { 0. };
            if show_tree {
                let tree = Rect::from_min_size(list.min, Vec2::new(nav_width, list.height()));
                self.draw_settings_tree(ui, tree, &items);
                p.line_segment(
                    [
                        tree.right_top() + Vec2::X * 0.5,
                        tree.right_bottom() + Vec2::X * 0.5,
                    ],
                    Stroke::new(1., BORDER()),
                );
            }
            let results = Rect::from_min_max(
                list.min + Vec2::X * (nav_width + if show_tree { 1. } else { 0. }),
                list.max,
            );
            let pointer = ui.input(|i| i.pointer.hover_pos());
            if pointer.is_some_and(|pos| results.contains(pos)) && self.settings.menu.is_none() {
                self.settings.scroll =
                    (self.settings.scroll - ui.input(|i| i.smooth_scroll_delta.y)).max(0.);
            }
            ui.scope_builder(UiBuilder::new().max_rect(results), |ui| {
                ui.set_clip_rect(results.intersect(ui.clip_rect()));
                self.draw_setting_results(ui, results, &items, show_tree);
            });
        }
        self.draw_settings_menu(ui, rect);
        if !self.settings.error.is_empty() {
            let msg = Rect::from_min_size(
                rect.left_bottom() + Vec2::new(margin, -42.),
                Vec2::new(rect.width() - 2. * margin, 32.),
            );
            p.rect_filled(msg, 4, PANEL_ALT());
            p.rect_stroke(msg, 4, Stroke::new(1., ERROR()), StrokeKind::Inside);
            label(
                &p,
                msg.shrink2(Vec2::new(9., 0.)),
                &self.settings.error,
                font(12.),
                FG(),
            );
            if ui
                .interact(msg, ui.scope_id().with("setting-error"), Sense::click())
                .clicked()
            {
                self.settings.error.clear();
            }
        }
        if self.settings.focus || self.settings.focus_control {
            ui.ctx().request_repaint();
        }
    }

    fn draw_settings_scopes(&mut self, ui: &mut Ui, header: Rect) {
        let p = ui.painter().clone();
        for (workspace, name, x, width) in [(false, "User", 0., 50.), (true, "Workspace", 50., 96.)]
        {
            let rect = Rect::from_min_size(header.min + Vec2::X * x, Vec2::new(width, 23.));
            let active = self.settings_scope_workspace == workspace;
            let resp = ui
                .interact(
                    rect,
                    ui.scope_id().with(("settings-scope", name)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if active || resp.hovered() {
                p.rect_filled(rect, 4, if active { WELCOME_CARD() } else { HOVER() });
            }
            p.text(
                rect.left_center() + Vec2::new(8., -1.),
                Align2::LEFT_CENTER,
                name,
                bold(13.),
                if active {
                    FG_BRIGHT()
                } else {
                    mix(FG(), FG_DIM(), 0.28)
                },
            );
            if resp.clicked() && !active {
                self.settings_scope_workspace = workspace;
                self.settings.drafts.clear();
                self.settings.scroll = 0.;
                self.settings.error.clear();
                self.settings.menu = None;
                ui.ctx().request_repaint();
            }
        }
        if header.width() >= 330. && !self.settings_scope_workspace {
            let name = if self.sync_state.enabled {
                "Settings Sync is On"
            } else {
                "Backup and Sync Settings"
            };
            let width = text_width(&p, name, font(12.)).ceil() + 17.;
            let button = Rect::from_min_max(header.right_top() - Vec2::X * width, header.max);
            let r = ui
                .interact(
                    button,
                    ui.scope_id().with("settings-backup"),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            p.rect_filled(
                button,
                4,
                if r.hovered() {
                    BUTTON_HOVER()
                } else {
                    BUTTON()
                },
            );
            p.text(
                button.center() - Vec2::Y * 1.5,
                Align2::CENTER_CENTER,
                name,
                font(12.),
                Color32::WHITE,
            );
            if r.clicked() {
                self.settings.show(Menu::Sync, button.left_bottom());
            }
        }
    }

    fn draw_settings_tree(&mut self, ui: &mut Ui, tree: Rect, items: &[Item]) {
        let query = !self.settings.query.is_empty();
        let mut branches = Vec::new();
        for &category in CATEGORIES {
            let subset = items
                .iter()
                .filter(|item| belongs(**item, category))
                .copied()
                .collect::<Vec<_>>();
            if query && subset.is_empty() {
                continue;
            }
            let mut groups = Vec::new();
            if category != "Commonly Used" {
                for &(_, key, ..) in &subset {
                    let group = subgroup(key);
                    if !group.is_empty() && !groups.contains(&group) {
                        groups.push(group);
                    }
                }
            }
            groups.sort_unstable();
            let expanded = if query {
                !self.settings.expanded_groups.contains(category)
            } else {
                self.settings.expanded_groups.contains(category)
            };
            branches.push((category, None, subset.len(), expanded));
            if expanded {
                for group in groups {
                    let n = subset
                        .iter()
                        .filter(|item| subgroup(item.1) == group)
                        .count();
                    branches.push((category, Some(group), n, false));
                }
            }
        }
        let height = branches.len() as f32 * 22.;
        let p = ui.painter().with_clip_rect(tree.intersect(ui.clip_rect()));
        if ui.rect_contains_pointer(tree) && self.settings.menu.is_none() {
            self.settings.tree_scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.settings.tree_scroll = self
            .settings
            .tree_scroll
            .clamp(0., (height - tree.height()).max(0.));
        for (i, (category, group, n, expanded)) in branches.into_iter().enumerate() {
            let row = Rect::from_min_size(
                tree.min
                    + Vec2::Y
                        * (22. * i as f32
                            - self.settings.tree_scroll
                            - if i == 0 { 0. } else { 2. }),
                Vec2::new(tree.width(), 22.),
            );
            if !row.intersects(tree) {
                continue;
            }
            let current = self
                .settings
                .category
                .or((!query).then_some("Commonly Used"));
            let selected = Some(category) == current && self.settings.subgroup == group;
            let r = ui.interact(
                row.intersect(tree),
                ui.scope_id().with(("setting-group", category, group)),
                Sense::click(),
            );
            if r.hovered() {
                p.rect_filled(row, 4, HOVER());
            }
            if selected && r.has_focus() {
                p.rect_stroke(
                    row,
                    4,
                    Stroke::new(1., controls::focus_border()),
                    StrokeKind::Inside,
                );
            }
            let fg = if selected {
                FG_BRIGHT()
            } else {
                mix(FG(), FG_DIM(), 0.3)
            };
            let can_expand = group.is_none()
                && category != "Commonly Used"
                && (!query
                    || items
                        .iter()
                        .any(|it| it.0 == category && !subgroup(it.1).is_empty()));
            if can_expand {
                p.text(
                    row.left_center() + Vec2::X * 19.,
                    Align2::CENTER_CENTER,
                    if expanded {
                        icons::CHEVRON_DOWN
                    } else {
                        icons::CHEVRON_RIGHT
                    }
                    .to_string(),
                    font(13.),
                    if selected { FG_BRIGHT() } else { FG_DIM() },
                );
            }
            let x = if group.is_some() { 38. } else { 30. };
            let name = group.unwrap_or(category);
            let caption = if query {
                format!("{name} ({n})")
            } else {
                name.to_string()
            };
            label(
                &p,
                Rect::from_min_max(row.min + Vec2::new(x, -0.5), row.max - Vec2::new(3., 0.5)),
                &caption,
                if selected { bold(13.) } else { font(13.) },
                fg,
            );
            if r.clicked() {
                if can_expand && !self.settings.expanded_groups.remove(category) {
                    self.settings.expanded_groups.insert(category);
                }
                self.settings.category = if query && selected {
                    None
                } else {
                    Some(category)
                };
                self.settings.subgroup = group;
                self.settings.scroll = 0.;
                r.request_focus();
                ui.ctx().request_repaint();
            }
        }
        controls::scrollbar(
            ui,
            ui.scope_id().with("settings-toc"),
            tree,
            height,
            &mut self.settings.tree_scroll,
        );
    }
    fn draw_setting_results(&mut self, ui: &mut Ui, port: Rect, items: &[Item], tree: bool) {
        let p = ui.painter().with_clip_rect(port.intersect(ui.clip_rect()));
        let query = !self.settings.query.is_empty();
        let category = self
            .settings
            .category
            .or((!query).then_some("Commonly Used"));
        let group = self.settings.subgroup;
        let mut visible = items
            .iter()
            .copied()
            .filter(|item| {
                category.is_none_or(|name| belongs(*item, name))
                    && group.is_none_or(|group| subgroup(item.1) == group)
            })
            .collect::<Vec<_>>();
        if category == Some("Commonly Used") {
            visible.sort_by_key(|item| COMMON.iter().position(|id| *id == item.1));
        } else if !query {
            visible.sort_by_key(|item| item.2);
        }
        let left = port.left()
            + if tree {
                37.
            } else if port.width() > 345. {
                24.
            } else {
                8.
            };
        let width = (port.right() - left - 32.).max(70.);
        let mut y = port.top() - self.settings.scroll;
        if !query {
            let title = group.or(category).unwrap_or("Commonly Used");
            label(
                &p,
                Rect::from_min_size(Pos2::new(left + 1., y), Vec2::new(width, 38.)),
                title,
                bold(26.),
                title_ink(),
            );
            y += 42.;
        }
        if visible.is_empty() {
            label(
                &p,
                Rect::from_min_size(Pos2::new(left, y + 10.), Vec2::new(width, 28.)),
                "No Settings Found",
                bold(15.),
                FG(),
            );
            let reset = Rect::from_min_size(Pos2::new(left, y + 38.), Vec2::new(144., 26.));
            if ui
                .interact(reset, ui.scope_id().with("settings-clear"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                self.settings.query.clear();
                self.settings.filter_changed();
                self.settings.focus = true;
            }
            label(&p, reset, "Clear Search Filters", font(13.), LINK());
            self.settings.focus_control = false;
        }
        let lang = self.settings.language().map(str::to_owned);
        for (_, id, name, description) in visible {
            let checkbox = matches!(kind(id), Kind::Toggle(_));
            let inset = if checkbox { 27. } else { 0. };
            let style = egui::TextFormat {
                font_id: font(13.),
                color: mix(FG(), FG_DIM(), 0.30),
                line_height: Some(18.),
                ..Default::default()
            };
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = (width - inset).max(20.);
            let mut rest = description;
            for (highlight, monospace) in [
                ("Files: Auto Save", false),
                ("auto save", false),
                ("afterDelay", true),
            ] {
                if !matches!(id, "editor.formatOnSave" | "files.autoSave") {
                    break;
                }
                if let Some((before, after)) = rest.split_once(highlight) {
                    job.append(before, 0., style.clone());
                    let mut special = style.clone();
                    if monospace {
                        special.font_id = mono(11.);
                        special.color = FG_DIM();
                        special.background = HOVER();
                    } else {
                        special.color = LINK();
                    }
                    job.append(highlight, 0., special);
                    rest = after;
                }
            }
            job.append(rest, 0., style);
            let desc = p.layout_job(job);
            let h = desc.size().y.max(18.)
                + if checkbox {
                    63.
                } else if id == "editor.fontSize" {
                    89.
                } else {
                    90.
                };
            let row = Rect::from_min_max(
                Pos2::new(port.left() + 4., y),
                Pos2::new(port.right() - 13., y + h - 8.),
            );
            if row.intersects(port) {
                let (value, modified, elsewhere) =
                    self.inspect_setting(self.settings_scope_workspace, lang.as_deref(), id);
                let display = catalog::display(id, value);
                let control_id = ui.scope_id().with((
                    "setting-value",
                    id,
                    self.settings_scope_workspace,
                    lang.as_deref(),
                ));
                let focused = ui.memory(|m| m.has_focus(control_id));
                let hover = ui.rect_contains_pointer(row);
                if hover || focused {
                    p.rect_filled(
                        row,
                        4,
                        if focused {
                            mix(EDITOR_BG(), HOVER(), 0.48)
                        } else {
                            BG()
                        },
                    );
                }
                let center = y + 20.;
                let target =
                    Rect::from_center_size(Pos2::new(left - 18., center), Vec2::splat(22.));
                if modified {
                    p.rect_filled(
                        Rect::from_min_size(Pos2::new(left - 33., y + 9.), Vec2::new(2., h - 25.)),
                        0,
                        ACCENT(),
                    );
                }
                let context = ui.input(|i| {
                    i.pointer.secondary_clicked()
                        && i.pointer
                            .interact_pos()
                            .is_some_and(|pos| row.intersect(port).contains(pos))
                });
                if hover || focused || context {
                    let r = ui
                        .interact(target, control_id.with("gear"), Sense::click())
                        .on_hover_text(format!("Manage {}\n{id}", name));
                    p.text(
                        target.center(),
                        Align2::CENTER_CENTER,
                        icons::SETTINGS_GEAR.to_string(),
                        font(15.),
                        if r.hovered() { FG_BRIGHT() } else { FG_DIM() },
                    );
                    if r.clicked() || context {
                        self.settings.show(
                            Menu::Setting(id),
                            r.interact_pointer_pos().unwrap_or(target.left_bottom()),
                        );
                    }
                }
                let mut job = egui::text::LayoutJob::default();
                job.wrap = egui::text::TextWrapping::truncate_at_width(width);
                let format = egui::TextFormat {
                    font_id: bold(13.),
                    color: title_ink(),
                    ..Default::default()
                };
                let (prefix, label) = name.rsplit_once(": ").unwrap_or(("", name));
                if !prefix.is_empty()
                    && (query
                        || category == Some("Commonly Used")
                        || category != Some("Text Editor"))
                {
                    job.append(
                        &format!("{prefix}: "),
                        0.,
                        egui::TextFormat {
                            color: mix(FG(), FG_DIM(), 0.3),
                            ..format.clone()
                        },
                    );
                }
                job.append(label, 0., format);
                if elsewhere || self.setting_needs_trust(self.settings_scope_workspace, id) {
                    let tag = if self.setting_needs_trust(self.settings_scope_workspace, id) {
                        "  (Requires Workspace Trust)"
                    } else if self.settings_scope_workspace {
                        "  (Also modified in User)"
                    } else {
                        "  (Also modified in Workspace)"
                    };
                    job.append(
                        tag,
                        0.,
                        egui::TextFormat {
                            font_id: font(13.),
                            italics: true,
                            color: FG_DIM(),
                            ..Default::default()
                        },
                    );
                }
                let heading = p.layout_job(job);
                p.galley(
                    Pos2::new(left, center - heading.size().y * 0.5),
                    heading,
                    FG(),
                );
                let input_top = y + 46. + desc.size().y;
                p.galley(Pos2::new(left + inset, y + 35.), desc, FG());
                let control = Rect::from_min_size(
                    Pos2::new(left, if checkbox { y + 37. } else { input_top }),
                    Vec2::new(width, 25.),
                );
                let focus = std::mem::take(&mut self.settings.focus_control);
                self.setting_control(ui, control, control_id, id, &display, focus);
            }
            y += h;
        }
        controls::scrollbar(
            ui,
            ui.scope_id().with("settings-list"),
            port,
            y - port.top() + self.settings.scroll + 20.,
            &mut self.settings.scroll,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_descriptions_ids_and_modified_filters_work_together() {
        assert_eq!(filtered("font size", |_| false)[0].1, "editor.fontSize");
        assert_eq!(filtered("@id:editor.wordWrap", |_| false).len(), 1);
        assert!(filtered("@id:editor.wordWrap @modified", |_| false).is_empty());
        assert_eq!(
            filtered("@modified font", |key| key == "editor.fontSize").len(),
            1
        );
        assert!(!filtered("@feature:terminal", |_| false).is_empty());
        let mut ids = HashSet::new();
        for &(cat, id, ..) in ITEMS {
            assert!(ids.insert(id));
            assert!(CATEGORIES.contains(&cat));
        }
        for key in COMMON {
            assert!(ids.contains(key));
        }
    }
}
