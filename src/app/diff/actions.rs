use super::*;

fn scroll_track(ui: &mut Ui, id: egui::Id, track: Rect, content: f32, y: &mut f32, wide: bool) {
    let max = (content - track.height()).max(0.);
    if !track.is_positive() || max == 0. {
        return;
    }
    let ratio = track.height() / content;
    let h = (track.height() * ratio).max(16.).min(track.height());
    let travel = track.height() - h;
    let thumb = Rect::from_min_size(
        track.min + Vec2::Y * (travel * (*y / max).clamp(0., 1.)),
        Vec2::new(track.width(), h),
    );
    let resp = ui.interact(track, id, Sense::click_and_drag());
    let alpha = if resp.dragged() {
        150
    } else if resp.hovered() {
        119
    } else if wide {
        84
    } else {
        52
    };
    ui.painter().rect_filled(
        thumb,
        if wide { 0 } else { 3 },
        if EDITOR_BG().r() < 140 {
            Color32::from_white_alpha(alpha)
        } else {
            Color32::from_black_alpha(alpha)
        },
    );
    if (resp.dragged() || resp.clicked())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
        let grab = ui.data_mut(|d| {
            let key = id.with("grab");
            if resp.drag_started() || resp.clicked() {
                d.insert_temp(
                    key,
                    if thumb.contains(start) {
                        start.y - thumb.top()
                    } else {
                        h * 0.5
                    },
                );
            }
            d.get_temp::<f32>(key).unwrap_or(h * 0.5)
        });
        *y = ((pos.y - track.top() - grab) / travel.max(1.)).clamp(0., 1.) * max;
        ui.ctx().request_repaint();
    }
}

impl VSCodeClone {
    fn revert_change(&mut self, index: usize) {
        let Some(tab) = self.tabs.get_mut(self.active_tab).filter(|t| t.editable()) else {
            return;
        };
        let Some(state) = &tab.diff_original else {
            return;
        };
        let Some(change) = state.script.changes.get(index) else {
            return;
        };
        if state.compared.as_ref() != tab.content {
            self.notify("The comparison changed. Select the change again.");
            return;
        }
        let Some(next) = change.revert(&state.left, &tab.content) else {
            return;
        };
        let line = change.new.start;
        tab.finish_edit();
        tab.content = next;
        tab.cursor_line = line.min(editor_line_count(&tab.content).saturating_sub(1));
        tab.cursor_col = 0;
        let at = char_index_at_line_col(&tab.content, tab.cursor_line, 0);
        tab.selection_request = Some((at, at));
        tab.preview = false;
        tab.multi.clear();
        tab.finish_edit();
        self.last_edit_at = Some(std::time::Instant::now());
        self.editor_focus_request = true;
    }
    fn index_block(&mut self, index: usize) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let (Some(file), Some(state)) = (tab.path.clone(), tab.diff_original.as_ref()) else {
            return;
        };
        if state.compared.as_ref() != tab.content {
            self.notify("The comparison changed. Select the change again.");
            return;
        }
        let Some(change) = state.script.changes.get(index) else {
            return;
        };
        let (stage, base, replacement) = match &state.source {
            Source::Staged => (
                false,
                state.compared.clone(),
                change.revert(&state.left, &tab.content),
            ),
            Source::Index => {
                let reverse = engine::Change {
                    old: change.new.clone(),
                    new: change.old.clone(),
                };
                (
                    true,
                    state.left.clone(),
                    reverse.revert(&tab.content, &state.left),
                )
            }
            _ => return,
        };
        if let Some(text) = replacement {
            self.git_patch(file, stage, base, text);
        }
    }
    pub(super) fn comparison_controls(&mut self, ui: &mut Ui, frame: &Frame) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let editable = tab.editable();
        let Some(state) = tab.diff_original.as_mut() else {
            return;
        };
        let id = ui.scope_id().with(("diff", tab.view_id));
        let p = ui
            .painter()
            .with_clip_rect(frame.rect.intersect(ui.clip_rect()));
        let h = editor_line_height();
        let offset = &mut tab.viewport.offset;
        let top = frame.rect.top()
            + if self.find.visible && frame.rect.height() > 145. {
                (33. - offset.y).max(0.)
            } else {
                0.
            };
        let origin = top - offset.y;
        let width = frame.overview.width() * 0.5;
        let scale = frame.overview.height() / self.editor_content_height.max(1.);
        let mouse = ui.input(|i| i.pointer.hover_pos());
        let gutter = if let Some(left) = frame.left {
            Rect::from_min_max(left.right_top(), frame.right.left_bottom())
        } else {
            Rect::from_min_size(frame.right.min, Vec2::new(35., frame.right.height()))
        };
        if let Some(left) = frame.left {
            let sash =
                Rect::from_min_max(gutter.right_top() - Vec2::X * 3., gutter.max + Vec2::X * 3.);
            let resp = ui
                .interact(sash, id.with("split"), Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if resp.dragged()
                && let Some(pos) = resp.interact_pointer_pos()
            {
                state.ratio = ((pos.x - frame.rect.left())
                    / (frame.overview.left() - frame.rect.left()).max(1.))
                .clamp(0.12, 0.88);
            }
            if resp.double_clicked() {
                state.ratio = 0.5;
            }
            if resp.hovered() || resp.dragged() {
                p.rect_filled(sash.shrink2(Vec2::X * 2.), 0, LINK());
            }
            let region = frame.left_text();
            let old = ui
                .interact(region, id.with("before"), Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::Text);
            let at = |pt: Pos2| {
                frame
                    .old_rows
                    .galley
                    .cursor_from_pos(pt - Pos2::new(region.left() - offset.x, origin))
                    .index
                    .0
            };
            if (old.dragged() || old.clicked())
                && let Some(pos) = old.interact_pointer_pos()
            {
                let point = at(pos);
                let mut start = point;
                if old.dragged() {
                    start = at(ui.input(|i| i.pointer.press_origin()).unwrap_or(pos));
                } else if ui.input(|i| i.modifiers.shift) {
                    start = state.left_selection.map_or(point, |s| s.0);
                }
                let mut end = point;
                if old.double_clicked() {
                    let (line, col) = line_col_at_char(&state.left, point);
                    if let Some((a, b, _)) = word_span_at(&state.left, line, col) {
                        start = point.saturating_sub(col) + a;
                        end = point.saturating_sub(col) + b;
                    }
                }
                state.left_selection = Some((start, end));
                state.left_focused = true;
                ui.memory_mut(|m| m.request_focus(id.with("before")));
                self.editor_focused = false;
                ui.ctx().request_repaint();
            }
            if ui.input(|i| {
                i.pointer.primary_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|pos| !left.contains(pos))
            }) || self.editor_focused
            {
                state.left_focused = false;
            }
            let mut track = left;
            track.min.x = track.right() - 14.;
            scroll_track(
                ui,
                id.with("old-track"),
                track,
                self.editor_content_height,
                &mut offset.y,
                false,
            );
        }
        let mut revert = None;
        let mut patch = None;
        let git = matches!(state.source, Source::Index | Source::Staged);
        let staged = matches!(state.source, Source::Staged);
        for (i, span) in frame.alignment.spans.iter().enumerate() {
            let c = &frame.script.changes[i];
            for (left, count, removed) in [
                (frame.overview.left(), c.old.len(), true),
                (frame.overview.left() + width, c.new.len(), false),
            ] {
                if count == 0 {
                    continue;
                }
                let row = span.start
                    + if !removed && frame.left.is_none() {
                        c.old.len()
                    } else {
                        0
                    };
                let y = (frame.overview.top() + row as f32 * h * scale).round();
                let mark = Rect::from_min_size(
                    Pos2::new(left, y),
                    Vec2::new(width, (count as f32 * h * scale).round().max(3.)),
                );
                p.rect_filled(
                    mark,
                    0,
                    if removed {
                        Color32::from_rgb(149, 61, 55)
                    } else {
                        Color32::from_rgb(47, 114, 55)
                    },
                );
            }
            let a = origin + span.start as f32 * h;
            let b = origin + span.end as f32 * h;
            if !(editable || staged) || b < frame.rect.top() || a > frame.rect.bottom() {
                continue;
            }
            let current =
                frame.cursor >= c.new.start && frame.cursor < c.new.start + c.new.len().max(1);
            if !current
                && !mouse.is_some_and(|pos| frame.rect.contains(pos) && pos.y >= a && pos.y <= b)
            {
                continue;
            }
            let x = gutter.center().x;
            let y = ((a + b) * 0.5).clamp(
                frame.rect.top() + 8.,
                frame.rect.bottom().max(frame.rect.top() + 16.) - 8.,
            );
            p.rect_filled(
                Rect::from_min_max(Pos2::new(x - 1., a), Pos2::new(x + 1., b)),
                0,
                mix(EDITOR_BG(), FG(), 0.12),
            );
            let shift = if git && editable { 9. } else { 0. };
            let button = |center: f32, glyph: char, title: &str| {
                let rect = Rect::from_center_size(Pos2::new(x, center), Vec2::new(20., 18.));
                let response = ui
                    .interact(rect, id.with((title, i)), Sense::click())
                    .on_hover_text(title);
                p.rect_filled(
                    rect,
                    3,
                    if response.hovered() {
                        HOVER()
                    } else {
                        mix(EDITOR_BG(), FG(), 0.12)
                    },
                );
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    glyph.to_string(),
                    font(16.),
                    FG(),
                );
                response.clicked()
            };
            let mid = y
                .max(frame.rect.top() + 9. + shift)
                .min(frame.rect.bottom() - 9. - shift);
            if editable
                && button(
                    mid - shift,
                    if frame.left.is_some() {
                        icons::ARROW_RIGHT
                    } else {
                        icons::DISCARD
                    },
                    "Revert Block",
                )
            {
                revert = Some(i);
            }
            if git
                && button(
                    mid + shift,
                    if staged { '\u{eb3b}' } else { icons::ADD },
                    if staged {
                        "Unstage Change"
                    } else {
                        "Stage Change"
                    },
                )
            {
                patch = Some(i);
            }
        }
        for (i, _) in frame
            .alignment
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.hidden > 0)
        {
            let y = origin + i as f32 * h;
            if y + h < frame.rect.top() || y > frame.rect.bottom() {
                continue;
            }
            let r = Rect::from_min_size(
                Pos2::new(frame.rect.left(), y),
                Vec2::new(frame.rect.width(), h),
            );
            if ui
                .interact(r, id.with(("expand", i)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Show Unchanged Lines")
                .clicked()
            {
                let at = frame.alignment.rows[..i]
                    .iter()
                    .rev()
                    .find_map(|r| r.new)
                    .map_or(0, |n| n + 1);
                state.expanded.insert(at);
                state.layout = None;
                ui.ctx().request_repaint();
            }
        }
        let mut right = frame.right;
        right.min.x = right.right() - 14.;
        scroll_track(
            ui,
            id.with("new-track"),
            right,
            self.editor_content_height,
            &mut offset.y,
            false,
        );
        scroll_track(
            ui,
            id.with("overview"),
            frame.overview,
            self.editor_content_height,
            &mut offset.y,
            true,
        );
        if let Some(index) = patch {
            self.index_block(index);
            ui.ctx().request_repaint();
        }
        if let Some(index) = revert {
            self.revert_change(index);
            ui.ctx().request_repaint();
        }
    }
}
impl VSCodeClone {
    pub(in crate::app) fn diff_actions(&self) -> Vec<(char, &'static str, &'static str)> {
        if let Some(multi) = self
            .tabs
            .get(self.active_tab)
            .and_then(|tab| tab.multi_diff.as_ref())
        {
            return multi.actions();
        }
        let Some(state) = self
            .tabs
            .get(self.active_tab)
            .and_then(|t| t.diff_original.as_ref())
        else {
            return Vec::new();
        };
        if state.snapshot() {
            return vec![(icons::GO_TO_FILE, "Open File", "diff-open")];
        }
        let mut items = vec![
            (icons::MAP, "Toggle Collapse Unchanged Regions", "diff-fold"),
            (
                icons::WHITESPACE,
                if state.ignore_space {
                    "Show Leading/Trailing Whitespace Differences"
                } else {
                    "Hide Leading/Trailing Whitespace Differences"
                },
                "diff-space",
            ),
        ];
        if state.path().is_some() {
            items.push((icons::ARROW_SWAP, "Swap Left and Right Side", "diff-swap"));
        } else {
            items.push((icons::GO_TO_FILE, "Open File", "diff-open"));
        }
        items.push((icons::ARROW_DOWN, "Next Change (Alt+F5)", "diff-next"));
        items.push((
            icons::ARROW_UP,
            "Previous Change (Shift+Alt+F5)",
            "diff-prev",
        ));
        items
    }

    pub(in crate::app) fn diff_action(&mut self, action: &str) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let Some(state) = tab.diff_original.as_mut() else {
            return;
        };
        state.left_focused = false;
        self.editor_focus_request = true;
        match action {
            "diff-next" | "diff-prev" => {
                let prev = action == "diff-prev";
                let changes = &state.script.changes;
                let here = tab.cursor_line;
                let at = if prev {
                    changes
                        .iter()
                        .rfind(|c| c.new.start < here)
                        .or(changes.last())
                } else {
                    changes
                        .iter()
                        .find(|c| c.new.start > here)
                        .or(changes.first())
                };
                if let Some(c) = at {
                    let line = c.new.start.min(state.script.new_count.saturating_sub(1));
                    tab.multi.clear();
                    tab.cursor_line = line;
                    tab.cursor_col = 0;
                    tab.selection_request = None;
                    tab.restore_position = true;
                    tab.viewport.seeking = true;
                    self.editor_scroll_target = None;
                    self.editor_cursor_restore = true;
                    state.review = None;
                } else {
                    self.notify("No changes in this file.");
                }
            }
            "diff-fold" | "diff-space" => {
                let (key, on) = if action == "diff-fold" {
                    (
                        "diffEditor.hideUnchangedRegions.enabled",
                        state.fold.is_none(),
                    )
                } else {
                    ("diffEditor.ignoreTrimWhitespace", !state.ignore_space)
                };
                if let Err(error) = self.update_setting(false, None, key, Some(on.into())) {
                    self.notify(error);
                }
            }
            "diff-side" | "diff-auto" | "diff-inline" => {
                state.mode = match action {
                    "diff-inline" => Mode::Inline,
                    "diff-side" => Mode::Side,
                    _ => Mode::Auto,
                };
                state.review = None;
                tab.viewport.seeking = true;
            }
            "diff-open" => {
                if let Some(path) = tab.path.clone() {
                    self.open_here(path, false);
                }
            }
            "diff-swap" => {
                let Some((a, b)) = state.path().map(Path::to_owned).zip(tab.path.clone()) else {
                    return;
                };
                let old = tab.view_id;
                let keep = tab.dirty() || tab.pinned;
                match self.compare_files(&b, &a, None) {
                    Err(error) => self.notify(error),
                    Ok(()) if !keep => {
                        if let Some(index) = self.tabs.iter().position(|t| t.view_id == old)
                            && index != self.active_tab
                        {
                            self.remove_tab(index);
                        }
                    }
                    _ => {}
                }
            }
            "diff-review" | "diff-review-prev" => {
                let groups = state.script.groups();
                if groups.is_empty() {
                    self.notify("No changes in this file.");
                    return;
                }
                let n = match state.review {
                    Some(n) if action == "diff-review-prev" => {
                        (n + groups.len() - 1) % groups.len()
                    }
                    Some(n) => (n + 1) % groups.len(),
                    None => {
                        let group = groups.iter().position(|range| {
                            state.script.changes[range.end - 1].new.end >= tab.cursor_line
                        });
                        group.unwrap_or(groups.len() - 1)
                    }
                };
                state.review = Some(n);
                state.review_offset = 0.;
                self.editor_focused = false;
                self.editor_focus_request = false;
                self.find.visible = false;
                self.suggest.close();
            }
            "diff-escape" => {
                if let Some(i) = state.review.take()
                    && let Some(g) = state.script.groups().get(i)
                {
                    tab.cursor_line = state.script.changes[g.start]
                        .new
                        .start
                        .min(state.script.new_count.saturating_sub(1));
                    tab.cursor_col = 0;
                    tab.selection_request = None;
                    tab.restore_position = true;
                }
            }
            _ => {}
        }
    }

    pub(in crate::app) fn diff_keys(&mut self, ctx: &egui::Context) {
        if self.terminal_focused
            || self.command_palette
            || self.inline_chat_open
            || self.tab_menu.is_some()
            || self.find.visible
        {
            return;
        }
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let Some(state) = tab.diff_original.as_mut() else {
            return;
        };
        if state.snapshot() {
            return;
        }
        let mut action = None;
        let mut copy = None;
        let review = state.review.is_some();
        let left = state.left_focused;
        let focused = self.editor_focused || left || review;
        ctx.input_mut(|input| {
            input.events.retain(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers: m,
                    ..
                } if !controls::is_modifier(*key) => {
                    match *key {
                        Key::F7 if focused && !m.ctrl && !m.alt => {
                            action = Some(if m.shift {
                                "diff-review-prev"
                            } else {
                                "diff-review"
                            })
                        }
                        Key::F5 if focused && m.alt && !m.ctrl => {
                            action = Some(if m.shift { "diff-prev" } else { "diff-next" })
                        }
                        Key::Escape if left || review => action = Some("diff-escape"),
                        Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown if review => {
                            let step = if matches!(key, Key::ArrowUp | Key::ArrowDown) {
                                editor_line_height()
                            } else {
                                tab.viewport_height.max(180.)
                            };
                            state.review_offset += if matches!(key, Key::ArrowUp | Key::PageUp) {
                                -step
                            } else {
                                step
                            };
                        }
                        Key::A if left && (m.ctrl || m.command) => {
                            state.left_selection = Some((0, state.left.chars().count()))
                        }
                        Key::C if left && (m.ctrl || m.command) => copy = state.left_selection,
                        Key::Home
                        | Key::End
                        | Key::ArrowLeft
                        | Key::ArrowRight
                        | Key::ArrowUp
                        | Key::ArrowDown
                            if left =>
                        {
                            let (anchor, at) = state.left_selection.unwrap_or_default();
                            let (line, col) = line_col_at_char(&state.left, at);
                            let n = state.left.chars().count();
                            let next = match *key {
                                Key::ArrowLeft => at.saturating_sub(1),
                                Key::ArrowRight => (at + 1).min(n),
                                Key::Home if m.ctrl => 0,
                                Key::End if m.ctrl => n,
                                Key::Home => at - col,
                                Key::End => char_index_at_line_col(&state.left, line, usize::MAX),
                                _ => char_index_at_line_col(
                                    &state.left,
                                    if *key == Key::ArrowUp {
                                        line.saturating_sub(1)
                                    } else {
                                        (line + 1).min(state.script.old_count - 1)
                                    },
                                    col,
                                ),
                            };
                            state.left_selection =
                                Some((if m.shift { anchor } else { next }, next));
                            let (line, _) = line_col_at_char(&state.left, next);
                            if let Some(row) = state
                                .layout
                                .as_ref()
                                .and_then(|l| l.original.get(line))
                                .copied()
                                .flatten()
                            {
                                let h = editor_line_height();
                                let y = row as f32 * h;
                                let scroll = &mut tab.viewport.offset.y;
                                *scroll =
                                    scroll.clamp((y + h - tab.viewport_height).max(0.).min(y), y);
                            }
                        }
                        _ => return !(review || left) || m.ctrl || m.command,
                    }
                    false
                }
                egui::Event::Copy if left => {
                    copy = state.left_selection;
                    false
                }
                egui::Event::Cut | egui::Event::Text(_) | egui::Event::Paste(_)
                    if left || review =>
                {
                    false
                }
                _ => true,
            })
        });
        if let Some((a, b)) = copy {
            let selected = if a == b {
                let line = line_col_at_char(&state.left, a).0;
                let line = format!("{}\n", state.left.split('\n').nth(line).unwrap_or_default());
                self.line_clipboard = Some(line.clone());
                line
            } else {
                self.line_clipboard = None;
                state
                    .left
                    .chars()
                    .skip(a.min(b))
                    .take(a.abs_diff(b))
                    .collect()
            };
            ctx.copy_text(selected);
        }
        if let Some(action) = action {
            self.diff_action(action);
            ctx.request_repaint();
        }
    }
}
