use super::*;
use controls::{focus_border, label, text_width, tool_button};

#[derive(Default)]
pub(super) struct View {
    pub report: usize,
    active: Option<Id>,
    list_scroll: f32,
    hide_list: bool,
    width: f32,
    drag_width: f32,
    revision: u64,
}

impl View {
    pub fn begin(&mut self) {
        self.list_scroll = 0.;
        self.select(0, None);
    }
    pub fn select(&mut self, n: usize, id: Option<Id>) {
        self.report = n;
        self.active = id;
        self.revision = self.revision.wrapping_add(1);
    }
}

fn output(ui: &mut Ui, rect: Rect, text: &str, tail: bool, id: egui::Id) {
    if !rect.is_positive() {
        return;
    }
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    egui::ScrollArea::both()
        .id_salt(id)
        .auto_shrink(false)
        .stick_to_bottom(tail)
        .show(&mut child, |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(text).font(mono(14.)).color(FG()))
                    .extend()
                    .selectable(true),
            );
        });
}

pub(super) fn comparison(ui: &mut Ui, rect: Rect, expected: &str, actual: &str, id: egui::Id) {
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    let middle = rect.center().x.round() - 6.;
    vline(&p, rect, middle, BORDER());
    for (n, (title, value, sign, color)) in [
        (
            "Expected",
            expected,
            "−",
            Color32::from_rgb(0xff, 0x70, 0x70),
        ),
        ("Actual", actual, "+", Color32::from_rgb(0x8d, 0xc3, 0x79)),
    ]
    .into_iter()
    .enumerate()
    {
        let left = if n == 0 { rect.left() } else { middle + 1. };
        let right = if n == 0 { middle } else { rect.right() };
        let column =
            Rect::from_min_max(Pos2::new(left, rect.top()), Pos2::new(right, rect.bottom()));
        let p = p.with_clip_rect(column.intersect(p.clip_rect()));
        p.text(
            column.min + Vec2::new(10., 9.),
            Align2::LEFT_CENTER,
            title,
            font(12.5),
            FG_DIM(),
        );
        let area = Rect::from_min_max(column.min + Vec2::Y * 20., column.max);
        if !area.is_positive() {
            continue;
        }
        let mut child = ui.new_child(UiBuilder::new().max_rect(area).id_salt(id.with(n)));
        child.spacing_mut().item_spacing.y = 0.;
        child.set_clip_rect(area.intersect(ui.clip_rect()));
        egui::ScrollArea::both()
            .id_salt(id.with(n))
            .auto_shrink(false)
            .show_rows(&mut child, 19., value.split('\n').count(), |ui, range| {
                let p = ui.painter().clone();
                let mut y = ui.max_rect().top();
                let lines = value.split('\n').skip(range.start).take(range.len());
                let mut width = area.width();
                for text in lines {
                    let w = text_width(&p, text, mono(14.));
                    width = width.max(w + 12.);
                    let line = Rect::from_min_size(
                        Pos2::new(ui.max_rect().left() + 10., y),
                        Vec2::new((area.width() - 14.).max(w), 19.),
                    );
                    p.rect_filled(line, 0, mix(BG(), color, 0.12));
                    p.rect_filled(
                        Rect::from_min_size(line.min, Vec2::new(w, 19.)),
                        1,
                        mix(BG(), color, 0.30),
                    );
                    p.text(
                        line.left_center() - Vec2::X * 10.,
                        Align2::LEFT_CENTER,
                        sign,
                        mono(14.),
                        FG_DIM(),
                    );
                    p.text(
                        line.left_center() - Vec2::Y,
                        Align2::LEFT_CENTER,
                        text,
                        mono(14.),
                        FG(),
                    );
                    y += 19. + ui.spacing().item_spacing.y;
                }
                ui.set_min_width(width);
            });
    }
}

pub(super) fn detail(ui: &mut Ui, rect: Rect, msg: &Message, id: egui::Id) {
    if let Some((expected, actual)) = msg.values() {
        comparison(ui, rect, expected, actual, id);
    } else {
        output(ui, rect.shrink2(Vec2::new(7., 1.)), &msg.text, false, id);
    }
}

impl VSCodeClone {
    pub(in crate::app) fn test_results_tools(&mut self, ui: &mut Ui, bar: Rect) -> f32 {
        let at = |x: f32| Pos2::new(bar.right() - x, bar.top() + 17.);
        if tool_button(
            ui,
            at(78.),
            icons::ARROW_SWAP,
            "Toggle Test History",
            false,
            true,
        ) {
            self.testing.results.hide_list ^= true;
        }
        if bar.width() > 160.
            && tool_button(
                ui,
                at(104.),
                icons::CLEAR_ALL,
                "Clear All Results",
                false,
                !self.testing.history.is_empty(),
            )
        {
            self.testing_action(ui.ctx(), "testing-clear");
        }
        let mut right = bar.right() - 116.;
        if bar.width() > 220. && self.testing.history.len() > 1 {
            if tool_button(ui, at(130.), icons::HISTORY, "Select Test Run", false, true) {
                self.test_menu(ui, at(130.) + Vec2::new(-140., 12.), view::Menu::History);
            }
            right -= 26.;
        }
        right
    }
    pub(in crate::app) fn draw_test_results(&mut self, ui: &mut Ui, rect: Rect) {
        if self.testing.history.is_empty() {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "No test results yet.",
                font(13.),
                FG_DIM(),
            );
            return;
        }
        let mut body = rect;
        if !self.testing.results.hide_list && rect.width() >= 380. {
            let view = &mut self.testing.results;
            let width = if view.width <= 0. {
                (rect.width() / 3.).round()
            } else {
                view.width
            }
            .clamp(165., rect.width() - 170.);
            body.max.x = rect.right() - width;
            vline(ui.painter(), rect, body.right(), BORDER());
            let separator =
                Rect::from_center_size(body.right_center(), Vec2::new(5., body.height()));
            let drag = ui
                .interact(
                    separator,
                    ui.scope_id().with("results-split"),
                    Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if drag.drag_started() {
                view.drag_width = width;
            }
            if drag.dragged() {
                view.width =
                    (view.drag_width - drag.drag_delta().x).clamp(165., rect.width() - 170.);
            }
            if drag.double_clicked() {
                view.width = 0.;
            }
            let list = Rect::from_min_max(body.right_top() + Vec2::X * 5., rect.max - Vec2::X * 4.);
            self.test_result_list(ui, list);
        }
        let view = &self.testing.results;
        let Some(report) = self.testing.history.get(view.report) else {
            return;
        };
        let selected = view.active.as_ref().and_then(|id| report.cases.get(id));
        let msg = selected.and_then(|c| c.messages.first());
        let text = selected
            .map(|c| c.output.as_str())
            .filter(|t| !t.is_empty())
            .unwrap_or(&report.output);
        let id = ui.scope_id().with(("output", view.revision));
        body.min.x += 24.;
        body.max.x -= 4.;
        if let Some(msg) = msg {
            detail(ui, body, msg, id);
        } else if !text.is_empty() {
            output(ui, body, text, true, id);
        } else {
            let text = selected
                .map(|c| c.status.label())
                .unwrap_or(if self.testing.running() {
                    "Running tests…"
                } else {
                    "No output was recorded."
                });
            ui.painter().text(
                body.center(),
                Align2::CENTER_CENTER,
                text,
                font(13.),
                FG_DIM(),
            );
        }
        if self.panel.key == Some(Key::C) && !text.is_empty() {
            ui.ctx()
                .copy_text(msg.map(|m| m.text.clone()).unwrap_or_else(|| text.into()));
        }
    }
    fn test_result_list(&mut self, ui: &mut Ui, rect: Rect) {
        let report = &self.testing.history[self.testing.results.report];
        let mut rows = report.order.iter().collect::<Vec<_>>();
        rows.sort_by_key(|id| std::cmp::Reverse(report.cases[*id].status.priority()));
        let view = &mut self.testing.results;
        let height = (rows.len() + 1) as f32 * 22.;
        if ui.rect_contains_pointer(rect) {
            view.list_scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        let mut open = None;
        let mut rerun = None;
        let mut context = None;
        if let Some(key) = self.panel.key {
            let from = rows
                .iter()
                .position(|id| Some(*id) == view.active.as_ref())
                .map_or(0, |i| i + 1);
            let next = match key {
                Key::ArrowDown => (from + 1).min(rows.len()),
                Key::ArrowUp => from.saturating_sub(1),
                Key::Home => 0,
                Key::End => rows.len(),
                Key::Enter => {
                    open = view.active.clone();
                    from
                }
                _ => from,
            };
            view.select(view.report, next.checked_sub(1).map(|i| rows[i].clone()));
            let y = next as f32 * 22.;
            view.list_scroll = view.list_scroll.min(y).max(y + 22. - rect.height());
        }
        view.list_scroll = view.list_scroll.clamp(0., (height - rect.height()).max(0.));
        let offset = view.list_scroll.round();
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let start = (offset / 22.) as usize;
        let end = (rows.len() + 1).min(start + (rect.height() / 22.) as usize + 2);
        let indent = 16.;
        for n in start..end {
            let row = Rect::from_min_size(
                rect.min + Vec2::Y * (n as f32 * 22. - offset),
                Vec2::new(rect.width(), 22.),
            );
            let id = n.checked_sub(1).map(|i| rows[i]);
            let current = view.active.as_ref() == id;
            let response = ui.interact(
                row.intersect(rect),
                ui.scope_id().with(("result", n)),
                Sense::click(),
            );
            let hovering = response.hovered();
            if current || hovering {
                p.rect_filled(
                    row,
                    4,
                    if current && self.panel.focused {
                        ACTIVE()
                    } else {
                        HOVER()
                    },
                );
            }
            if current && self.panel.focused {
                p.rect_stroke(row, 4, Stroke::new(1., focus_border()), StrokeKind::Inside);
            }
            let mut title = row.translate(-Vec2::Y);
            title.min.x += 33.;
            if let Some(id) = id {
                let case = &report.cases[id];
                let (icon, color) = view::glyph(case.status);
                vline(&p, row, row.left() + indent, mix(BG(), FG_DIM(), 0.35));
                p.text(
                    row.left_center() + Vec2::X * 46.,
                    Align2::CENTER_CENTER,
                    icon.to_string(),
                    font(16.),
                    color,
                );
                title.min.x += 25.;
                let name = self
                    .testing
                    .index
                    .get(id)
                    .and_then(|i| self.testing.items.get(*i))
                    .map(|i| i.label.as_str())
                    .or_else(|| id.ids.last().map(|s| s.as_str()))
                    .unwrap_or("Test");
                if hovering {
                    title.max.x -= 24.;
                }
                label(&p, title, name, font(13.), FG());
                title.min.x += text_width(&p, name, font(13.)) + 6.;
                let parent = id.parent();
                let filename = parent
                    .as_ref()
                    .and_then(|id| self.testing.index.get(id))
                    .map(|&i| self.testing.items[i].label.as_str());
                let info = case
                    .messages
                    .first()
                    .and_then(|m| m.text.lines().next())
                    .or(filename)
                    .unwrap_or("");
                if title.width() > 8. {
                    label(&p, title, info, font(12.), FG_DIM());
                }
                if hovering {
                    p.text(
                        row.right_center() - Vec2::X * 13.,
                        Align2::CENTER_CENTER,
                        icons::PLAY.to_string(),
                        font(16.),
                        FG(),
                    );
                }
                if response.secondary_clicked() {
                    context = Some((
                        response.interact_pointer_pos().unwrap_or(row.center()),
                        id.clone(),
                    ));
                }
            } else {
                label(&p, title, &report.label, font(13.), FG_BRIGHT());
                if let Some(controller) = report
                    .selection
                    .first()
                    .and_then(|id| self.testing.providers.get(&id.source))
                {
                    response.clone().on_hover_text(&controller.label);
                }
            }
            if response.clicked() {
                if response
                    .interact_pointer_pos()
                    .is_some_and(|pos| pos.x > row.right() - 24.)
                    && id.is_some()
                {
                    rerun = id.cloned();
                } else {
                    view.select(view.report, id.cloned());
                    if response.double_clicked() {
                        open = id.cloned();
                    }
                }
            }
        }
        controls::scrollbar(
            ui,
            ui.scope_id().with("result-scroll"),
            rect,
            height,
            &mut view.list_scroll,
        );
        if let Some(id) = open {
            self.open_test_location(&id, true, false);
        }
        if let Some(id) = rerun {
            self.queue_tests(Selection::Item(id), 2);
        }
        if let Some((point, id)) = context {
            self.test_menu(ui, point, view::Menu::Item(id));
        }
    }
}
