use super::*;
use controls::{label, text_width, tool_button};

pub(super) struct Peek {
    id: Id,
    view: u64,
    line: usize,
    height: usize,
    reveal: bool,
    placement: Option<(Rect, Rect)>,
}
pub(in crate::app) enum Action {
    Run(usize),
    Menu(usize, Pos2),
    Peek(usize),
}

impl State {
    pub(in crate::app) fn gutter_entry(&self, file: &Path, line: usize) -> Option<usize> {
        self.lines.get(file)?.get(&line).copied()
    }
    pub(in crate::app) fn paint_test(
        &self,
        p: &egui::Painter,
        hit: &Response,
        rect: Rect,
        index: usize,
    ) -> Option<Action> {
        let item = self.items.get(index)?;
        let status = self.status(&item.id);
        let (icon, color) = if hit.hovered() || status == Status::Unset {
            (
                if status.busy() {
                    icons::DEBUG_STOP
                } else if item.branch {
                    icons::RUN_ALL
                } else {
                    icons::PLAY
                },
                Color32::from_rgb(0x73, 0xc9, 0x91),
            )
        } else {
            view::glyph(status)
        };
        p.text(
            Pos2::new(rect.left() + 10., rect.center().y),
            Align2::CENTER_CENTER,
            icon.to_string(),
            font(16.),
            color,
        );
        hit.clone()
            .on_hover_text(format!(
                "{} ({})\nClick to run, right-click for more actions.",
                item.label,
                status.label()
            ))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if hit.secondary_clicked() {
            Some(Action::Menu(
                index,
                hit.interact_pointer_pos().unwrap_or(rect.center()),
            ))
        } else if hit.clicked() {
            Some(Action::Run(index))
        } else {
            None
        }
    }
    pub(in crate::app) fn paint_failure(
        &self,
        ui: &mut Ui,
        p: &egui::Painter,
        file: &Path,
        line: usize,
        at: Pos2,
    ) -> Option<Action> {
        let id = self.failures.get(file)?.get(&line)?;
        let msg = self.latest.get(id)?.messages.first()?;
        let label = msg.summary();
        let color = Color32::from_rgb(0xf4, 0x87, 0x71);
        let icon = icons::ERROR;
        let x = at.x + 19.;
        let width = (text_width(p, &label, font(11.)) + 19.)
            .min(330.)
            .min(p.clip_rect().right() - x - 4.);
        if width < 26. {
            return None;
        }
        let rect = Rect::from_min_size(Pos2::new(x, at.y - 10.), Vec2::new(width, 20.));
        let response = ui
            .interact(
                rect.intersect(p.clip_rect()),
                ui.scope_id().with(("test-diagnostic", line)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(&msg.text);
        let fill = if response.hovered() {
            mix(color, Color32::WHITE, 0.12)
        } else {
            color
        };
        p.rect_filled(rect, 2, fill);
        p.add(egui::Shape::convex_polygon(
            vec![
                rect.left_top() + Vec2::X * 2.,
                rect.left_bottom() + Vec2::X * 2.,
                rect.left_center() - Vec2::X * 9.,
            ],
            fill,
            Stroke::NONE,
        ));
        p.text(
            rect.left_center() + Vec2::X * 6.,
            Align2::CENTER_CENTER,
            icon.to_string(),
            font(11.),
            Color32::WHITE,
        );
        controls::label(
            p,
            Rect::from_min_max(rect.min + Vec2::new(14., -1.), rect.max - Vec2::new(3., 1.)),
            &label,
            font(11.),
            Color32::WHITE,
        );
        // The multiline text editor is laid out after these decorations and
        // covers the whole line. Intercept the initial press in the badge.
        if ui.rect_contains_pointer(rect.intersect(p.clip_rect()))
            && ui.input(|i| i.pointer.primary_pressed())
        {
            Some(Action::Peek(*self.index.get(id)?))
        } else {
            None
        }
    }

    pub(in crate::app) fn reserve(
        &mut self,
        view: u64,
        port: Rect,
        rows: &mut viewport::Rows,
    ) -> Option<usize> {
        let peek = self.peek.as_mut().filter(|p| p.view == view)?;
        let available = (port.height() / editor_line_height()).floor().max(4.) as usize;
        peek.height = peek.height.min(available.saturating_sub(2).max(3));
        rows.reserve_after(peek.line, peek.height)
    }
    pub(in crate::app) fn position(&mut self, port: Rect, row: usize, scroll: &mut f32) {
        let Some(peek) = &mut self.peek else {
            return;
        };
        let h = editor_line_height();
        let height = peek.height as f32 * h;
        let start = row as f32 * h;
        if peek.reveal {
            *scroll = scroll
                .max(start + height + h - port.height())
                .min((start - 2. * h).max(0.));
            peek.reveal = false;
        }
        let rect = Rect::from_min_size(
            Pos2::new(port.left(), port.top() + start - *scroll + 6.),
            Vec2::new(port.width(), height - 9.),
        );
        peek.placement = Some((rect, port));
    }
    pub(in crate::app) fn over(&self, pos: Pos2) -> bool {
        self.peek
            .as_ref()
            .and_then(|p| p.placement)
            .is_some_and(|(r, port)| r.intersect(port).contains(pos))
    }
    pub(in crate::app) fn dismiss_peek(&mut self) {
        self.peek = None;
    }
}

impl VSCodeClone {
    pub(in crate::app) fn test_gutter_action(&mut self, ui: &Ui, action: Action) {
        let index = match action {
            Action::Run(i) | Action::Menu(i, _) | Action::Peek(i) => i,
        };
        let Some(item) = self.testing.items.get(index) else {
            return;
        };
        let id = item.id.clone();
        match action {
            Action::Run(_) if self.testing.status(&id).busy() => self.cancel_tests(),
            Action::Run(_)
                if self.str_setting("testing.defaultGutterClickAction", "run") != "contextMenu" =>
            {
                let kind = if self.str_setting("testing.defaultGutterClickAction", "run") == "debug"
                {
                    4
                } else {
                    2
                };
                self.queue_tests(Selection::Item(id), kind);
            }
            Action::Menu(_, at) => self.test_menu(ui, at, view::Menu::Item(id)),
            Action::Run(_) => {
                if let Some(at) = ui.input(|i| i.pointer.interact_pos()) {
                    self.test_menu(ui, at, view::Menu::Item(id));
                }
            }
            Action::Peek(_) => self.peek_test(&id),
        }
    }
    pub(super) fn peek_test(&mut self, id: &Id) {
        let Some(case) = self.testing.latest.get(id) else {
            return;
        };
        let Some(msg) = case.messages.first() else {
            self.open_test_location(id, true, false);
            return;
        };
        let line = msg
            .line
            .or_else(|| self.testing.item(id).and_then(|i| i.line))
            .unwrap_or_default();
        let lines = msg
            .values()
            .map(|(l, r)| l.lines().count().max(r.lines().count()) + 4)
            .unwrap_or_else(|| msg.text.lines().count() + 3);
        self.peek.dismiss();
        self.open_test_location(id, true, false);
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        self.testing.peek = Some(Peek {
            id: id.clone(),
            view: tab.view_id,
            line,
            height: lines.clamp(5, 15),
            reveal: true,
            placement: None,
        });
    }
    pub(super) fn next_failure(&mut self, reverse: bool) {
        let mut failed = self
            .testing
            .items
            .iter()
            .filter(|i| {
                self.testing
                    .latest
                    .get(&i.id)
                    .is_some_and(|r| r.status.failed())
            })
            .map(|i| &i.id)
            .collect::<Vec<_>>();
        if failed.is_empty() {
            self.notify("There are no failed tests.");
            return;
        }
        if reverse {
            failed.reverse();
        }
        let index = self
            .testing
            .peek
            .as_ref()
            .and_then(|p| failed.iter().position(|&id| id == &p.id))
            .map_or(0, |i| (i + 1) % failed.len());
        self.peek_test(&failed[index].clone());
    }
    pub(super) fn draw_test_peek(&mut self, ui: &mut Ui) {
        let Some(peek) = self.testing.peek.as_mut() else {
            return;
        };
        let Some((rect, port)) = peek.placement.take() else {
            return;
        };
        let id = peek.id.clone();
        if !port.intersects(rect) || rect.width() < 78. {
            return;
        }
        let Some(msg) = self
            .testing
            .latest
            .get(&id)
            .and_then(|c| c.messages.first())
        else {
            return;
        };
        let Some(item) = self.testing.item(&id) else {
            return;
        };
        let mut action = "";
        ui.scope_builder(UiBuilder::new().max_rect(rect).id_salt("test-peek"), |ui| {
            ui.set_clip_rect(port.intersect(ui.clip_rect()));
            let p = ui.painter().clone();
            let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 25.));
            let body = Rect::from_min_max(header.left_bottom(), rect.max - Vec2::Y);
            let border = Color32::from_rgb(0xc7, 0x2e, 0x21);
            p.rect_filled(rect, 0, EDITOR_BG());
            p.rect_filled(header, 0, mix(EDITOR_BG(), border, 0.12));
            for y in [rect.top(), header.bottom(), rect.bottom() - 1.] {
                hline(&p, rect, y, border);
            }
            let x = header.left() + 104.;
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(x - 6., header.top()),
                    Pos2::new(x, header.top() - 6.),
                    Pos2::new(x + 6., header.top()),
                ],
                border,
                Stroke::NONE,
            ));
            let mut right = header.right() - 13.;
            for (icon, tip, name) in [
                (icons::CLOSE, "Close (Escape)", "close"),
                (icons::TERMINAL, "Show Test Results", "show"),
                (icons::DEBUG_RESTART, "Run Test Again", "rerun"),
                (icons::ARROW_DOWN, "Next Failure", "next"),
                (icons::ARROW_UP, "Previous Failure", "prev"),
            ] {
                if right < header.left() + 60. {
                    break;
                }
                if tool_button(
                    ui,
                    Pos2::new(right, header.center().y),
                    icon,
                    tip,
                    false,
                    true,
                ) {
                    action = name;
                }
                right -= 22.;
            }
            let mut title = Rect::from_min_max(
                header.min + Vec2::new(20., -1.),
                Pos2::new(right, header.bottom() - 1.),
            );
            let name = msg.text.lines().next().unwrap_or("Test failure");
            label(&p, title, name, font(13.), FG());
            title.min.x += text_width(&p, name, font(13.)) + 6.;
            if title.width() > 12. {
                label(&p, title, &item.label, font(12.), FG_DIM());
            }
            let mut content = body;
            content.min.x += 20.;
            results::detail(ui, content, msg, ui.scope_id().with("peek-body"));
        });
        match action {
            "close" => self.testing.peek = None,
            "next" | "prev" => self.next_failure(action == "prev"),
            "rerun" => self.queue_tests(Selection::Item(id), 2),
            "show" => {
                let n = self
                    .testing
                    .history
                    .iter()
                    .position(|r| r.cases.contains_key(&id))
                    .unwrap_or(0);
                self.testing.results.select(n, Some(id));
                self.testing_action(ui.ctx(), "testing-show-results");
            }
            _ => {}
        }
    }
}
