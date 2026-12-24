use super::*;
use controls::{focus_border, label, search_field, text_width, tool_button as button};
use engine::Hit;

impl Search {
    pub(super) fn draw_dialog(&mut self, ui: &mut Ui, root: Rect) {
        let ctx = ui.ctx().clone();
        let rect = Rect::from_center_size(
            root.center(),
            Vec2::new(
                460_f32.min(root.width() - 16.),
                160_f32.min(root.height() - 16.),
            ),
        );
        let p = ui.painter().clone();
        ui.interact(
            root,
            ui.scope_id().with("search-modal-shield"),
            Sense::click_and_drag(),
        );
        p.rect_filled(root, 0, Color32::from_black_alpha(100));
        controls::popup(&p, rect);
        let top = rect.min + Vec2::new(23., 26.);
        let Some(target) = self.confirm else {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Replacing matches…",
                font(14.),
                FG(),
            );
            return;
        };
        let (matches, files) = match target {
            Target::All => (self.count, self.files.len()),
            Target::File(i) => (self.files[i].hits.len(), 1),
            Target::Match(..) => (1, 1),
        };
        let title = format!(
            "Replace {} in {}?",
            count_word(matches, "occurrence", "occurrences"),
            count_word(files, "file", "files")
        );
        label(
            &p,
            Rect::from_min_size(top - Vec2::Y * 12., Vec2::new(rect.width() - 46., 24.)),
            &title,
            bold(14.),
            FG_BRIGHT(),
        );
        let message = if self.replacement.is_empty() {
            format!("Remove all displayed matches for “{}”?", self.query.text)
        } else {
            format!("Replace “{}” with “{}”?", self.query.text, self.replacement)
        };
        label(
            &p,
            Rect::from_min_size(top + Vec2::Y * 15., Vec2::new(rect.width() - 46., 23.)),
            &message,
            font(13.),
            FG(),
        );
        label(
            &p,
            Rect::from_min_size(top + Vec2::Y * 39., Vec2::new(rect.width() - 46., 23.)),
            "Unsaved editors will remain unsaved.",
            font(12.),
            FG_DIM(),
        );
        let cancel = Rect::from_min_size(
            rect.right_bottom() - Vec2::new(107., 48.),
            Vec2::new(84., 27.),
        );
        let apply = cancel
            .translate(Vec2::new(-115., 0.))
            .expand2(Vec2::new(9., 0.));
        let opening = self.started_frame == Some(ctx.cumulative_frame_nr());
        if VSCodeClone::text_button(ui, cancel, "Cancel", "search-cancel", false)
            || ui.input(|i| i.key_pressed(Key::Escape))
        {
            self.confirm = None;
        } else if VSCodeClone::text_button(
            ui,
            apply,
            if matches == 1 {
                "Replace"
            } else {
                "Replace All"
            },
            "search-apply",
            true,
        ) || (!opening && ui.input_mut(|i| controls::take_plain_key(i, Key::Enter)))
        {
            self.confirm = None;
            self.transaction = Transaction::new(self, target);
            ctx.request_repaint();
        }
    }

    fn fields(&mut self, ui: &mut Ui, rect: Rect) -> f32 {
        let focus = self.focus.take();
        let x = rect.left() + 21.;
        let right = rect.right() - 10.;
        let top = rect.top() + 39.;
        let width = (right - x).max(42.);
        let y = top + 13.;
        if button(
            ui,
            Pos2::new(rect.left() + 11., y + if self.replacing { 16. } else { 0. }),
            if self.replacing {
                icons::CHEVRON_DOWN
            } else {
                icons::CHEVRON_RIGHT
            },
            "Toggle Replace",
            false,
            true,
        ) {
            self.replacing ^= true;
            self.select_field(Field::Query);
        }
        let options = width > 128.;
        let input = Rect::from_min_size(Pos2::new(x, top), Vec2::new(width, 26.));
        search_field(
            ui,
            input,
            &mut self.query.text,
            Field::Query.id(),
            "Search",
            if options { 69. } else { 6. },
            focus == Some(Field::Query),
            &self.error,
        );
        if options {
            for (i, (icon, tip, active)) in [
                (
                    icons::CASE_SENSITIVE,
                    "Match Case (Alt+C)",
                    &mut self.query.case_sensitive,
                ),
                (
                    icons::WHOLE_WORD,
                    "Match Whole Word (Alt+W)",
                    &mut self.query.whole,
                ),
                (
                    icons::REGEX,
                    "Use Regular Expression (Alt+R)",
                    &mut self.query.regex,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                if button(
                    ui,
                    Pos2::new(right - 56. + i as f32 * 22., y),
                    icon,
                    tip,
                    *active,
                    true,
                ) {
                    *active ^= true;
                    self.focus = Some(Field::Query);
                }
            }
        }
        if self.replacing {
            let mut other = input.translate(Vec2::Y * 32.);
            other.max.x -= 28.;
            let preserve = other.width() >= 70.;
            search_field(
                ui,
                other,
                &mut self.replacement,
                Field::Replacement.id(),
                "Replace",
                if preserve { 25. } else { 4. },
                focus == Some(Field::Replacement),
                "",
            );
            if preserve
                && button(
                    ui,
                    Pos2::new(other.right() - 12., other.center().y),
                    icons::PRESERVE_CASE,
                    "Preserve Case (Alt+P)",
                    self.preserve,
                    true,
                )
            {
                self.preserve ^= true;
                self.select_field(Field::Replacement);
            }
            if button(
                ui,
                Pos2::new(right - 12., other.center().y),
                icons::REPLACE_ALL,
                "Replace All (Ctrl+Alt+Enter)",
                false,
                self.can_replace(),
            ) {
                self.request_replace(ui.ctx(), Target::All);
            }
        }
        let mut below = top + 26. + if self.replacing { 32. } else { 0. };
        if button(
            ui,
            Pos2::new(right - 10., below + 8.),
            icons::ELLIPSIS,
            "Toggle Search Details (Alt+J)",
            false,
            true,
        ) {
            self.details ^= true;
            self.select_field(if self.details {
                Field::Include
            } else {
                Field::Query
            });
        }
        if self.details {
            for (field, value, caption, hint) in [
                (
                    Field::Include,
                    &mut self.include,
                    "files to include",
                    "e.g. *.ts, src/**/include",
                ),
                (
                    Field::Exclude,
                    &mut self.exclude,
                    "files to exclude",
                    "e.g. *.ts, !src/**/exclude",
                ),
            ] {
                ui.painter().text(
                    Pos2::new(x, below + 12.),
                    Align2::LEFT_CENTER,
                    caption,
                    font(11.),
                    FG(),
                );
                let area = Rect::from_min_size(Pos2::new(x, below + 22.), Vec2::new(width, 25.));
                let focused = focus == Some(field) || ui.memory(|m| m.has_focus(field.id()));
                search_field(
                    ui,
                    area,
                    value,
                    field.id(),
                    if focused { hint } else { "" },
                    27.,
                    focus == Some(field),
                    "",
                );
                if field == Field::Include {
                    if button(
                        ui,
                        Pos2::new(right - 12., area.center().y),
                        icons::SPLIT_HORIZONTAL,
                        "Search only in Open Editors",
                        self.open_only,
                        true,
                    ) {
                        self.open_only ^= true;
                    }
                } else if button(
                    ui,
                    Pos2::new(right - 12., area.center().y),
                    icons::SETTINGS_GEAR,
                    "Use Exclude Settings and Ignore Files",
                    !self.ignore_off,
                    true,
                ) {
                    self.ignore_off ^= true;
                }
                below += 47.;
            }
            below -= 9.;
        }
        below + 11.
    }
    fn header(&mut self, ui: &mut Ui, rect: Rect) {
        let center = rect.top() + 17.;
        let active = !self.query.text.is_empty();
        ui.painter().text(
            Pos2::new(rect.left() + 13., center),
            Align2::LEFT_CENTER,
            "Search",
            bold(12.),
            FG(),
        );
        let controls = [
            (icons::REFRESH, "Refresh", active),
            (icons::CLEAR_ALL, "Clear Search Results", active),
            (icons::NEW_FILE, "Open New Search Editor", true),
            (
                if self.tree {
                    icons::LIST_TREE
                } else {
                    icons::SORT_PRECEDENCE
                },
                "Toggle Search View Mode",
                self.count > 0,
            ),
            (
                icons::COLLAPSE_ALL,
                if self.collapsed.is_empty() {
                    "Collapse All"
                } else {
                    "Expand All"
                },
                self.count > 0,
            ),
        ];
        for (i, (icon, tip, enabled)) in controls.into_iter().enumerate() {
            let x = rect.right() - 16. - (4 - i) as f32 * 26.;
            if x < rect.left() + 77. {
                continue;
            }
            if button(ui, Pos2::new(x, center), icon, tip, false, enabled) {
                match i {
                    0 => self.invalidate(),
                    1 => {
                        self.query.text.clear();
                        self.replacement.clear();
                        self.reset();
                        self.select_field(Field::Query);
                    }
                    2 => self.deferred_open = true,
                    3 => {
                        self.tree ^= true;
                        self.collapsed.clear();
                        self.regroup();
                    }
                    _ => self.collapse_all(),
                }
            }
        }
    }
    pub(super) fn draw(&mut self, ui: &mut Ui, rect: Rect, app: &mut VSCodeClone) {
        self.header(ui, rect);
        let top = self.fields(ui, rect);
        self.update(app, ui.ctx(), false);
        if self.focus.is_some() {
            ui.ctx().request_repaint();
        }
        let p = ui.painter().clone();
        let x = rect.left() + 23.;
        let w = (rect.right() - x - 14.).max(1.);
        if self.query.text.is_empty() {
            return;
        }
        if !self.error.is_empty() {
            label(
                &p,
                Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, 26.)),
                &self.error,
                font(12.),
                ERROR(),
            );
            return;
        }
        if self.count == 0 {
            if self.active() {
                p.text(
                    Pos2::new(x, top + 10.),
                    Align2::LEFT_CENTER,
                    "Searching…",
                    font(13.),
                    FG_DIM(),
                );
            } else {
                let text = if self.open_only {
                    "No results found in open editors."
                } else if !self.include.is_empty() || !self.exclude.is_empty() {
                    "No results found. Review your include and exclude patterns."
                } else {
                    "No results found. Review your configured exclusions and check your gitignore files - "
                };
                let galley = p.layout(text.to_owned(), font(13.), FG_DIM(), w);
                let last = galley.rows.last().map_or(0., |r| r.rect().right());
                let mut y = top + galley.size().y - 8.;
                p.galley(Pos2::new(x, top), galley, FG_DIM());
                if !self.open_only && self.include.is_empty() && self.exclude.is_empty() {
                    let mut at = x + last;
                    if at + 96. > rect.right() {
                        at = x;
                        y += 18.;
                    }
                    if link(ui, Pos2::new(at, y), "Open Settings") {
                        app.open_settings();
                    }
                }
            }
            return;
        }
        let summary = format!(
            "{}{} {} in {}",
            self.count,
            if self.truncated { "+" } else { "" },
            if self.count == 1 { "result" } else { "results" },
            count_word(self.files.len(), "file", "files")
        );
        let total = if text_width(&p, &summary, font(13.)) + 119. < w {
            format!("{summary} - ")
        } else {
            summary
        };
        let summary_rect = Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, 20.));
        label(&p, summary_rect, &total, font(13.), FG_DIM());
        if self.skipped > 0 {
            ui.interact(
                summary_rect,
                ui.scope_id().with("search-skipped"),
                Sense::hover(),
            )
            .on_hover_text(format!(
                "Skipped {} unreadable or oversized files.",
                self.skipped
            ));
        }
        let end = x + text_width(&p, &total, font(13.));
        if total.ends_with(" - ") && link(ui, Pos2::new(end, top + 10.), "Open in editor") {
            self.deferred_open = true;
        }
        let port = Rect::from_min_max(
            Pos2::new(rect.left() + 5., top + 27.),
            rect.right_bottom() - Vec2::new(6., 4.),
        );
        if port.is_positive() {
            self.results(ui, port, app);
        }
    }
}

fn link(ui: &mut Ui, at: Pos2, text: &str) -> bool {
    let w = text_width(ui.painter(), text, font(13.));
    let response = ui
        .interact(
            Rect::from_min_size(at - Vec2::Y * 9., Vec2::new(w, 18.)),
            ui.scope_id().with(text),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter()
        .text(at, Align2::LEFT_CENTER, text, font(13.), LINK());
    if response.hovered() {
        ui.painter().line_segment(
            [at + Vec2::Y * 8., at + Vec2::new(w, 8.)],
            Stroke::new(1., LINK()),
        );
    }
    response.clicked()
}
fn preview(p: &egui::Painter, row: Rect, hit: &Hit, replacement: Option<&str>) {
    if !row.is_positive() {
        return;
    }
    let p = p.with_clip_rect(row.intersect(p.clip_rect()));
    let f = font(13.);
    let y = row.center().y;
    let mut text = hit.before.as_str();
    let max_prefix =
        (row.width() - text_width(&p, &hit.matched, f.clone()).min(row.width() / 2.) - 15.)
            .max(20.);
    let mut elided = false;
    if text_width(&p, text, f.clone()) > max_prefix {
        let mut chars = text.char_indices().map(|(i, _)| i).collect::<Vec<_>>();
        chars.push(text.len());
        let start = chars
            .partition_point(|&start| text_width(&p, &text[start..], f.clone()) > max_prefix - 12.);
        text = &text[chars[start.min(chars.len() - 1)]..];
        elided = true;
    }
    let mut x = row.left();
    if elided {
        x = p
            .text(
                Pos2::new(x, y),
                Align2::LEFT_CENTER,
                "…",
                f.clone(),
                FG_DIM(),
            )
            .right();
    }
    x = p
        .text(Pos2::new(x, y), Align2::LEFT_CENTER, text, f.clone(), FG())
        .right();
    let width = (text_width(&p, &hit.matched, f.clone()) + 1.).max(2.);
    let mark = Rect::from_min_size(Pos2::new(x, y - 8.), Vec2::new(width, 16.));
    let remove = replacement.is_some();
    p.rect_filled(
        mark,
        0,
        if remove {
            mix(BG(), ERROR(), 0.24)
        } else {
            mix(BG(), ACCENT(), 0.4)
        },
    );
    p.text(
        Pos2::new(x, y),
        Align2::LEFT_CENTER,
        &hit.matched,
        f.clone(),
        FG(),
    );
    if remove {
        p.line_segment(
            [mark.left_center(), mark.right_center()],
            Stroke::new(1., FG()),
        );
    }
    x += width;
    if let Some(new) = replacement {
        let w = text_width(&p, new, f.clone()) + 2.;
        p.rect_filled(
            Rect::from_min_size(Pos2::new(x, y - 8.), Vec2::new(w, 16.)),
            0,
            mix(BG(), SUCCESS(), 0.24),
        );
        p.text(
            Pos2::new(x + 1., y),
            Align2::LEFT_CENTER,
            new,
            f.clone(),
            FG(),
        );
        x += w;
    }
    p.text(Pos2::new(x, y), Align2::LEFT_CENTER, &hit.after, f, FG());
}

enum Action {
    Dismiss(Row),
    Open(Row, bool, bool),
    Replace(Target),
}
impl Search {
    fn results(&mut self, ui: &mut Ui, port: Rect, app: &mut VSCodeClone) {
        let p = ui.painter().with_clip_rect(port.intersect(ui.clip_rect()));
        let height = self.rows.len() as f32 * ROW;
        let limit = (height - port.height()).max(0.);
        if ui.rect_contains_pointer(port) {
            let delta = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            self.scroll -= delta;
        }
        if self.reveal {
            if let Some(i) = self.selected {
                let top = i as f32 * ROW;
                if top < self.scroll {
                    self.scroll = top;
                }
                if top + ROW > self.scroll + port.height() {
                    self.scroll = top + ROW - port.height();
                }
            }
            self.reveal = false;
        }
        self.scroll = self.scroll.clamp(0., limit);
        let first = (self.scroll / ROW).floor() as usize;
        let end = (first + (port.height() / ROW).ceil() as usize + 1).min(self.rows.len());
        let mut action = None;
        for index in first..end {
            let row = self.rows[index];
            let r = Rect::from_min_size(
                Pos2::new(port.left(), port.top() + index as f32 * ROW - self.scroll),
                Vec2::new(port.width(), ROW),
            );
            let y = r.center().y;
            let id = ui.scope_id().with(("search-row", index));
            let response = ui.interact(r.intersect(port), id, Sense::click());
            let selected = self.selected == Some(index);
            let hover = ui.rect_contains_pointer(r.intersect(port));
            if selected || hover {
                p.rect_filled(r, 4, if selected { ACTIVE() } else { HOVER() });
                if selected {
                    p.rect_stroke(r, 4, Stroke::new(1., focus_border()), StrokeKind::Inside);
                }
            }
            let mut right = r.right() - 11.;
            let tools = hover || selected;
            let mut tool_clicked = false;
            if tools {
                for k in 0..if self.can_replace() && !matches!(row, Row::Folder(_)) {
                    2
                } else {
                    1
                } {
                    let center = Pos2::new(right - 11., y);
                    let area = Rect::from_center_size(center, Vec2::splat(20.));
                    let is_file = matches!(row, Row::File(_));
                    let glyph = if k == 0 {
                        icons::CLOSE
                    } else if is_file {
                        icons::REPLACE_ALL
                    } else {
                        icons::REPLACE
                    };
                    let tooltip = if k == 0 {
                        "Dismiss"
                    } else if is_file {
                        "Replace All in File"
                    } else {
                        "Replace"
                    };
                    let tool = ui
                        .interact(area.intersect(port), id.with(k), Sense::click())
                        .on_hover_text(tooltip);
                    if tool.hovered() {
                        p.rect_filled(area, 4, ACTIVE());
                    }
                    p.text(
                        center,
                        Align2::CENTER_CENTER,
                        glyph.to_string(),
                        font(16.),
                        FG(),
                    );
                    if tool.clicked() {
                        action = match (k, row) {
                            (0, _) => Some(Action::Dismiss(row)),
                            (_, Row::File(i)) => Some(Action::Replace(Target::File(i))),
                            (_, Row::Hit(i, j)) => Some(Action::Replace(Target::Match(i, j))),
                            _ => None,
                        };
                        tool_clicked = true;
                    }
                    right -= 23.;
                }
            }
            let indent = if self.tree && !matches!(row, Row::Folder(_)) {
                15.
            } else {
                0.
            };
            let x = r.left() + indent;
            match row {
                Row::File(i) | Row::Folder(i) => {
                    let file = &self.files[i];
                    let folder = matches!(row, Row::Folder(_));
                    let path = if folder {
                        file.path.parent().unwrap_or(&app.workspace)
                    } else {
                        &file.path
                    };
                    let closed = self.collapsed.contains(path);
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    p.text(
                        Pos2::new(x + 19., y),
                        Align2::CENTER_CENTER,
                        if closed {
                            icons::CHEVRON_RIGHT
                        } else {
                            icons::CHEVRON_DOWN
                        }
                        .to_string(),
                        font(16.),
                        FG_DIM(),
                    );
                    let pos = Pos2::new(x + 40., y);
                    if folder {
                        if !app.file_icons.folder(&p, pos, path, !closed, false) {
                            p.text(
                                pos,
                                Align2::CENTER_CENTER,
                                if closed {
                                    icons::FOLDER
                                } else {
                                    icons::FOLDER_OPENED
                                }
                                .to_string(),
                                font(16.),
                                FG_DIM(),
                            );
                        }
                    } else {
                        app.file_icons.paint(&p, pos, path, 20.);
                    }
                    if !folder && !tools {
                        let count = file.hits.len().to_string();
                        let w = (text_width(&p, &count, font(11.)) + 12.).max(18.);
                        let area =
                            Rect::from_min_size(Pos2::new(right - w, y - 7.), Vec2::new(w, 18.));
                        p.rect_filled(area, 9, BADGE());
                        p.text(
                            area.center(),
                            Align2::CENTER_CENTER,
                            count,
                            font(11.),
                            Color32::WHITE,
                        );
                        right -= w + 8.;
                    }
                    let mut area =
                        Rect::from_min_max(Pos2::new(x + 52., y - 11.), Pos2::new(right, y + 11.));
                    label(&p, area, &name, font(13.), FG());
                    if !self.tree
                        && let Some(parent) = app.scope.label_path(path).parent()
                    {
                        area.min.x += text_width(&p, &name, font(13.)) + 6.;
                        label(&p, area, &parent.to_string_lossy(), font(12.), FG_DIM());
                    }
                    response
                        .clone()
                        .on_hover_text(path.to_string_lossy().as_ref());
                }
                Row::Hit(i, j) => {
                    let hit = &self.files[i].hits[j];
                    let new = (self.replacing && !self.replacement.is_empty()).then(|| {
                        if let Some(value) = hit.preview.as_ref() {
                            value.clone()
                        } else if self.preserve {
                            preserve_case_replacement(&hit.matched, &self.replacement)
                        } else {
                            self.replacement.clone()
                        }
                    });
                    let area = Rect::from_min_max(
                        Pos2::new(x + 38., r.top()),
                        Pos2::new(right, r.bottom()),
                    );
                    preview(&p, area, hit, new.as_deref());
                    response.clone().on_hover_text(format!(
                        "{}:{}   {}{}{}",
                        hit.line + 1,
                        hit.column + 1,
                        hit.before,
                        hit.matched,
                        hit.after
                    ));
                }
            }
            if response.clicked() && !tool_clicked {
                self.selected = Some(index);
                self.list_focus = true;
                ui.memory_mut(|m| m.stop_text_input());
                action = Some(Action::Open(
                    row,
                    response.double_clicked(),
                    ui.input(|i| i.modifiers.ctrl),
                ));
            }
        }
        controls::scrollbar(
            ui,
            ui.scope_id().with("search-scroll"),
            port,
            height,
            &mut self.scroll,
        );
        match action {
            Some(Action::Open(row, keep, side)) => self.open_row(app, row, keep, side),
            Some(Action::Dismiss(row)) => self.dismiss(row),
            Some(Action::Replace(target)) => self.request_replace(ui.ctx(), target),
            None => {}
        }
    }
}
