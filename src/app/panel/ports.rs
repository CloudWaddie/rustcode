//! Local listeners and user-added localhost addresses. Pinning a port never
//! changes how the service listens or exposes it to another machine.
use super::*;

#[derive(Default)]
pub(super) struct Ports {
    pub adding: bool,
    offset: f32,
}

impl VSCodeClone {
    pub(super) fn draw_ports(&mut self, ui: &mut Ui, mut body: Rect) {
        if !self.ports_scanned {
            self.scan_listening_ports();
        }
        let p = ui.painter().clone();
        let compact = body.width() < 390.;
        let show_process = body.width() >= 520.;
        if self.panel.ports.adding {
            let field = Rect::from_min_size(
                body.min + Vec2::new(14., 7.),
                Vec2::new((body.width() - 115.).clamp(62., 204.), 24.),
            );
            let id = field_id(6);
            let focus = self.panel.request == Some(Target::Port);
            let enter = ui.memory(|m| m.has_focus(id)) && ui.input(|i| i.key_pressed(Key::Enter));
            let port = self
                .port_input
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|n| *n > 0);
            let error = if !self.port_input.is_empty() && port.is_none() {
                "Enter a port from 1 to 65535"
            } else {
                ""
            };
            controls::search_field(
                ui,
                field,
                &mut self.port_input,
                id,
                "Port number",
                6.,
                focus,
                error,
            );
            let button = Rect::from_min_size(field.right_top() + Vec2::X * 8., Vec2::new(74., 24.));
            if Self::text_button(ui, button, "Add", "add-port", true) || enter {
                if let Some(value) = self
                    .port_input
                    .trim()
                    .parse::<u16>()
                    .ok()
                    .filter(|n| *n > 0)
                {
                    if !self.manual_ports.contains(&value) {
                        self.manual_ports.push(value);
                    }
                    self.port_input.clear();
                    self.panel.ports.adding = false;
                    ui.memory_mut(|m| m.surrender_focus(id));
                } else {
                    self.notify("Enter a port from 1 to 65535");
                    ui.memory_mut(|m| m.request_focus(id));
                }
            }
            body.min.y += 38.;
        }
        let header = Rect::from_min_size(body.min, Vec2::new(body.width(), 26.));
        let addr = if compact { 14. } else { 102. };
        let process = (body.width() * 0.54).max(300.);
        let name = |x: f32, title: &str| {
            p.text(
                header.left_center() + Vec2::new(x, -1.),
                Align2::LEFT_CENTER,
                title,
                bold(12.),
                FG(),
            );
        };
        if !compact {
            name(14., "Port");
        }
        name(addr, "Local Address");
        if show_process {
            name(process, "Running Process");
        }
        p.line_segment(
            [header.left_bottom(), header.right_bottom()],
            Stroke::new(1., BORDER()),
        );
        body.min.y += 26.;
        if !body.is_positive() {
            return;
        }
        let mut rows = self.discovered_ports.clone();
        for &port in &self.manual_ports {
            if !rows.iter().any(|v| v.0 == port) {
                rows.push((
                    port,
                    format!("http://localhost:{port}"),
                    "Added manually".into(),
                ));
            }
        }
        rows.sort_by_key(|item| item.0);
        if rows.is_empty() {
            let b = Rect::from_center_size(body.center(), Vec2::new(134., 26.));
            if Self::text_button(ui, b, "Add Local Port", "new-port", true) {
                self.panel.ports.adding = true;
                ui.ctx().request_repaint();
                ui.memory_mut(|m| m.request_focus(field_id(6)));
            }
            return;
        }
        let p = p.with_clip_rect(body);
        let height = rows.len() as f32 * 24.;
        let offset = &mut self.panel.ports.offset;
        if ui.rect_contains_pointer(body) {
            *offset -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        *offset = offset.clamp(0., (height - body.height()).max(0.));
        for (i, (port, url, process_name)) in rows.into_iter().enumerate() {
            let r = Rect::from_min_size(
                body.min + Vec2::Y * (i as f32 * 24. - *offset),
                Vec2::new(body.width(), 24.),
            );
            if !body.intersects(r) {
                continue;
            }
            if ui.rect_contains_pointer(r) {
                p.rect_filled(r, 4, HOVER());
            }
            let field = |start: f32, end: f32| {
                Rect::from_min_max(r.min + Vec2::new(start, -1.), r.min + Vec2::new(end, 23.))
            };
            if !compact {
                label(
                    &p,
                    field(14., addr - 8.),
                    &port.to_string(),
                    font(13.),
                    FG(),
                );
            }
            let link = field(
                addr,
                if show_process {
                    process - 8.
                } else {
                    r.width() - 66.
                },
            );
            label(&p, link, &url, font(13.), LINK());
            if ui
                .interact(
                    link.intersect(body),
                    ui.scope_id().with(("local-link", port)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(&url)
                .clicked()
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
            }
            if show_process {
                label(
                    &p,
                    field(process, r.width() - 66.),
                    &process_name,
                    font(12.),
                    FG(),
                );
            }
            if !body.contains(r.center()) {
                continue;
            }
            ui.push_id(port, |ui| {
                if tool_button(
                    ui,
                    r.right_center() - Vec2::X * 48.,
                    icons::COPY,
                    "Copy Local Address",
                    false,
                    true,
                ) {
                    ui.ctx().copy_text(url);
                }
                if self.manual_ports.contains(&port)
                    && tool_button(
                        ui,
                        r.right_center() - Vec2::X * 22.,
                        icons::CLOSE,
                        "Remove Local Port",
                        false,
                        true,
                    )
                {
                    self.manual_ports.retain(|&item| item != port);
                }
            });
        }
        controls::scrollbar(ui, ui.scope_id().with("port-scroll"), body, height, offset);
    }
}
