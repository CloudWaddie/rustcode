use super::*;

fn word_bounds(line: &str, col: usize) -> Option<(usize, usize, String)> {
    let word = word_span_at(line, 0, col);
    if let Some((a, b, word)) = word
        && col <= b
    {
        return Some((a, b, word));
    }
    let ch = line.chars().nth(col)?;
    (!ch.is_whitespace()).then(|| (col, col + 1, String::new()))
}
impl VSCodeClone {
    pub(in crate::app) fn update_hover(
        &mut self,
        ui: &Ui,
        rows: &viewport::Rows,
        port: Rect,
        editor: Vec2,
        origin: Pos2,
        blocked: bool,
    ) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let view = tab.view_id;
        let previous = self
            .hover
            .current
            .as_ref()
            .filter(|q| q.target.view == view);
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let sticky = self.custom_setting("editor.hover.sticky", true);
        let keyboard = self.hover.keyboard == Some(view);
        if self.hover.dismissed.is_some() && !keyboard {
            return;
        }
        if sticky
            && pointer.is_some_and(|pt| self.hover.contains(pt))
            && self.hover.keyboard.is_none()
        {
            if previous.is_some() {
                self.hover.last_frame = self.frame_counter;
                self.hover.left = None;
            }
            return;
        }
        if blocked || self.command_palette || self.suggest.visible() || self.code_actions.open() {
            return;
        }
        let mouse = pointer.filter(|p| port.contains(*p) && !ui.input(|i| i.pointer.any_down()));
        let pinned = previous.is_some_and(|q| {
            q.keyboard && q.target.line == tab.cursor_line && q.column == tab.cursor_col
        });
        let (row, line, column) = if keyboard || (pinned && !ui.input(|i| i.pointer.is_moving())) {
            let Some(row) = rows.at(tab.cursor_line, tab.cursor_col) else {
                return;
            };
            (row, tab.cursor_line, tab.cursor_col)
        } else if let Some(pos) =
            mouse.filter(|_| self.custom_setting("editor.hover.enabled", true))
        {
            let row = ((pos.y - origin.y) / editor_line_height()).floor().max(0.) as usize;
            let Some(&line) = rows.lines.get(row).filter(|&&l| l < rows.first.len()) else {
                return;
            };
            let cols = rows.columns(row);
            let x = pos.x - origin.x;
            if x > rows.x(row, cols.end) + 1. || x < rows.x(row, cols.start) - 1. {
                return;
            }
            // A caret snaps to the nearest boundary. A hover refers to the
            // character under the pointer even on its right-hand half.
            let mut col = rows.column_at(row, x);
            if col > cols.start && x < rows.x(row, col) {
                col -= 1;
            }
            (row, line, col)
        } else {
            return;
        };
        let Some(source) = tab.content.split('\n').nth(line) else {
            return;
        };
        let (start, end, word) = if let Some(word) = word_bounds(source, column) {
            word
        } else if keyboard || !self.extension_hover_providers.is_empty() {
            (column, column + 1, String::new())
        } else {
            return;
        };
        let version =
            extension_api::uri(tab).and_then(|file| self.extension_host.model.version(&file));
        let server_version = tab
            .path
            .as_ref()
            .and_then(|p| self.lsp_versions.get(p))
            .map(|(v, _)| *v);
        let target = Target {
            view,
            line,
            start,
            end,
            word,
            version,
            server_version,
        };
        self.hover.keyboard = None;
        let fresh = previous.is_none_or(|q| q.target != target);
        let delay = self
            .num_setting("editor.hover.delay", 300.)
            .clamp(0., 60000.) as u64;
        self.hover.last_frame = self.frame_counter;
        self.hover.left = None;
        if fresh {
            self.cancel_hover();
            self.hover.current = Some(Query {
                target,
                column,
                keyboard,
                created: Instant::now(),
                delay: Duration::from_millis(if keyboard { 0 } else { delay }),
                anchor: Rect::NOTHING,
                editor,
                sequence: None,
                replies: vec![],
                diagnostics: vec![],
                debug: None,
                cache: None,
                scroll: 0.,
            });
        }
        let Some(q) = self.hover.current.as_mut() else {
            return;
        };
        if keyboard {
            q.keyboard = true;
            q.delay = Duration::ZERO;
        }
        let elapsed = q.created.elapsed();
        let lead = q.delay / 2;
        if elapsed < lead {
            ui.ctx().request_repaint_after(lead - elapsed);
        } else if q.sequence.is_none() {
            self.ask_hover_providers();
            ui.ctx().request_repaint();
        }
        let Some(q) = self.hover.current.as_mut() else {
            return;
        };
        q.editor = editor;
        let (a, b) = q.range();
        let cols = rows.columns(row);
        let left = origin.x + rows.x(row, a.max(cols.start));
        let right = origin.x + rows.x(row, b.min(cols.end));
        let top = origin.y + row as f32 * editor_line_height();
        q.anchor = Rect::from_min_size(
            pos2(left, top),
            vec2((right - left).max(2.), editor_line_height()),
        )
        .intersect(port);
    }

    pub(in crate::app) fn draw_document_hover(&mut self, ui: &Ui, root: Rect) {
        if self.hover.last_frame != self.frame_counter {
            self.hover.keyboard = None;
            if self.hover.current.is_none() {
                return;
            }
            if self.hover.area.is_some()
                && self.custom_setting("editor.hover.sticky", true)
                && !ui.input(|i| {
                    i.pointer.any_pressed()
                        || i.key_pressed(Key::Escape)
                        || i.events
                            .iter()
                            .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
                })
            {
                let left = self.hover.left.get_or_insert_with(Instant::now);
                if left.elapsed() < Duration::from_millis(180) {
                    ui.ctx().request_repaint_after(Duration::from_millis(50));
                } else {
                    self.cancel_hover();
                    return;
                }
            } else {
                self.cancel_hover();
                return;
            }
        }
        let above = self.custom_setting("editor.hover.above", true);
        let Some(q) = self.hover.current.as_mut() else {
            return;
        };
        if !q.anchor.is_positive() || self.command_palette {
            return;
        }
        let elapsed = q.created.elapsed();
        if elapsed < q.delay {
            ui.ctx().request_repaint_after(q.delay - elapsed);
            return;
        }
        let debug = self
            .debug_hover_values
            .get(&q.target.word)
            .filter(|_| self.debug_stopped && self.debug_active);
        if debug != q.debug.as_ref() {
            q.debug = debug.cloned();
            q.cache = None;
        }
        let max_width = (q.editor.x * 0.66 + 2.)
            .max(752.)
            .min((root.width() - 20.).max(1.));
        let rev = theme_revision();
        let width = max_width.to_bits();
        let size = editor_font_size().to_bits();
        if q.cache
            .as_ref()
            .is_none_or(|(r, w, s, _)| (*r, *w, *s) != (rev, width, size))
        {
            let mut groups = Vec::new();
            if let Some(value) = &q.debug {
                groups.push(vec![Content::Code(
                    String::new(),
                    format!("{}: {value}", q.target.word),
                )]);
            }
            if !q.diagnostics.is_empty() {
                groups.push(q.diagnostics.clone());
            }
            groups.extend(
                q.replies
                    .iter()
                    .filter(|r| !r.documents.is_empty())
                    .map(|r| r.documents.clone()),
            );
            q.cache = Some((rev, width, size, HoverPlan::new(ui, &groups, max_width)));
        }
        let plan = &q.cache.as_ref().unwrap().3;
        if plan.size.y <= 0. {
            self.hover.area = None;
            return;
        }
        let available_above = (q.anchor.top() - root.top() - 4.).max(0.);
        let available_below = (root.bottom() - q.anchor.bottom() - 4.).max(0.);
        let height = plan
            .size
            .y
            .min((q.editor.y * 0.25 + 2.).max(252.))
            .min(available_above.max(available_below));
        if height < 12. {
            return;
        }
        let up = if above {
            available_above >= height
        } else {
            available_below < height
        };
        let x = q
            .anchor
            .left()
            .min(root.right() - plan.size.x - 5.)
            .max(root.left() + 5.);
        let y = if up {
            q.anchor.top() - height
        } else {
            q.anchor.bottom()
        };
        let area = Rect::from_min_size(pos2(x.round(), y.round()), vec2(plan.size.x, height));
        self.hover.area = Some(area);
        ui.interact(
            area,
            ui.scope_id().with("hover-hit"),
            Sense::click_and_drag(),
        );
        q.scroll = q.scroll.min((plan.size.y - height).max(0.));
        let layer = egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("editor-documentation"),
        );
        let p = ui.ctx().layer_painter(layer);
        let fill = themed("editorHoverWidget.background", PANEL_ALT());
        let edge = themed("editorHoverWidget.border", BORDER());
        let shade = themed(
            "editor.hoverHighlightBackground",
            Color32::from_rgba_unmultiplied(38, 79, 120, 54),
        );
        p.rect_filled(q.anchor, 0, shade);
        for i in (1..=5).rev() {
            p.rect_filled(
                area.expand(i as f32 * 1.8).translate(vec2(0., 1.)),
                8 + i,
                Color32::from_black_alpha(9),
            );
        }
        p.rect_filled(area, 8, fill);
        p.rect_stroke(area, 8, Stroke::new(1., edge), StrokeKind::Inside);
        plan.paint(ui, &p, area, q.scroll);
        if height < plan.size.y {
            let ratio = height / plan.size.y;
            p.rect_filled(
                Rect::from_min_size(
                    pos2(area.right() - 8., area.top() + q.scroll * ratio),
                    vec2(7., height * ratio),
                ),
                2,
                themed("scrollbarSlider.background", Color32::from_white_alpha(48)),
            );
        }
    }
}
