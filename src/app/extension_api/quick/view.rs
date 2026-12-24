use super::*;
use controls::{focus_border, label, popup, scrollbar, text_width};
use egui::text::{CCursor, CCursorRange};
const ROW: f32 = 22.;

fn check(p: &egui::Painter, center: Pos2, checked: bool) {
    let rect = Rect::from_center_size(center, Vec2::splat(15.));
    p.rect_filled(rect, 3, themed("checkbox.background", BG()));
    p.rect_stroke(
        rect,
        3,
        Stroke::new(1., themed("checkbox.border", FG_DIM())),
        StrokeKind::Inside,
    );
    if checked {
        p.text(
            center,
            Align2::CENTER_CENTER,
            icons::CHECK.to_string(),
            font(16.),
            FG(),
        );
    }
}

fn button(ui: &mut Ui, id: egui::Id, center: Pos2, spec: &Value, enabled: bool) -> bool {
    let icon = codicon_markup(&format!("$({})", string(&spec["icon"])));
    let rect = Rect::from_center_size(center, Vec2::splat(21.));
    let mut hit = ui.interact(rect, id, Sense::click());
    let tip = string(&spec["tooltip"]);
    if !tip.is_empty() {
        hit = hit.on_hover_text(tip);
    }
    if hit.hovered() && enabled || spec["checked"] == true {
        ui.painter().rect_filled(rect, 3, HOVER());
    }
    let glyph = if icon.chars().count() == 1 {
        icon
    } else {
        icons::ELLIPSIS.to_string()
    };
    ui.painter().text(
        center,
        Align2::CENTER_CENTER,
        glyph,
        font(16.),
        if enabled { FG() } else { FG_DIM() },
    );
    enabled && hit.clicked()
}

impl Quick {
    fn title(&self) -> String {
        let title = string(&self.options["title"]);
        if let Some(step) = index(&self.options["step"]) {
            let count = index(&self.options["totalSteps"])
                .map(|total| format!("/{total}"))
                .unwrap_or_default();
            format!("{title} ({step}{count})")
        } else {
            title.to_owned()
        }
    }

    fn input_selection(&self) -> CCursorRange {
        let range = &self.options["valueSelection"];
        let offset = |n| CCursor::new(scalar_at_utf16_col(&self.value, n));
        let start = index(&range[0]).unwrap_or(0);
        let end = index(&range[1]).unwrap_or(usize::MAX);
        CCursorRange::two(offset(start), offset(end))
    }

    fn field(&mut self, app: &mut VSCodeClone, ui: &mut Ui, id: egui::Id, mut rect: Rect) -> bool {
        let p = ui.painter().clone();
        let enabled = self.enabled();
        let many = self.many();
        let mut accept = false;
        let mut badge = 0.;
        if many {
            let point = rect.left_center() + Vec2::X * 7.5;
            check(
                &p,
                point,
                !self.rows.is_empty() && self.rows.iter().all(|r| self.selected.contains(&r.item)),
            );
            if ui
                .interact(
                    Rect::from_center_size(point, Vec2::splat(18.)),
                    id.with("all"),
                    Sense::click(),
                )
                .on_hover_text("Toggle All")
                .clicked()
                && enabled
            {
                self.toggle_all();
                self.send(app, "selection", json!({"indices":self.selected}));
            }
            rect.min.x += 20.;
            let ok = Rect::from_min_max(rect.right_top() - Vec2::X * 35., rect.max);
            let hit = ui.interact(ok, id.with("ok"), Sense::click());
            p.rect_filled(
                ok,
                4,
                if hit.hovered() {
                    mix(BUTTON(), FG(), 0.1)
                } else {
                    BUTTON()
                },
            );
            p.text(
                ok.center(),
                Align2::CENTER_CENTER,
                "OK",
                font(12.),
                Color32::WHITE,
            );
            accept = hit.clicked() && enabled;
            rect.max.x -= 41.;
        }
        for (i, spec) in array(&self.options["buttons"]).iter().enumerate().rev() {
            if spec["location"] == 2 {
                let center = rect.right_center() - Vec2::X * 11.;
                if button(ui, id.with(("btn", i)), center, spec, enabled) {
                    self.send(app, "button", json!({"button":i}));
                }
                rect.max.x -= 26.;
            }
        }
        let (message, severity) = self.validation();
        let border = if message.is_empty() {
            focus_border()
        } else {
            match severity {
                1 => themed("inputValidation.infoBorder", LINK()),
                2 => themed(
                    "inputValidation.warningBorder",
                    Color32::from_rgb(191, 136, 3),
                ),
                _ => themed("inputValidation.errorBorder", Color32::from_rgb(190, 17, 0)),
            }
        };
        p.rect_filled(rect, 4, themed("input.background", BG()));
        p.rect_stroke(rect, 4, Stroke::new(1., border), StrokeKind::Inside);
        if many && rect.width() > 130. {
            let text = format!("{} Selected", self.selected.len());
            badge = text_width(&p, &text, font(11.)) + 12.;
            let b = Rect::from_center_size(
                rect.right_center() - Vec2::X * (badge * 0.5 + 4.),
                Vec2::new(badge, 19.),
            );
            p.rect_filled(b, 10, themed("badge.background", BUTTON()));
            p.text(
                b.center(),
                Align2::CENTER_CENTER,
                text,
                font(11.),
                themed("badge.foreground", Color32::WHITE),
            );
        }
        for (i, spec) in array(&self.options["buttons"]).iter().enumerate().rev() {
            if spec["location"] == 3 {
                let center = rect.right_center() - Vec2::X * (badge + 13.);
                if button(ui, id.with(("btn", i)), center, spec, enabled) {
                    self.send(app, "button", json!({"button":i}));
                }
                badge += 24.;
            }
        }
        if !self.pick || !string(&self.options["prompt"]).is_empty() || !message.is_empty() {
            let r = Rect::from_min_size(rect.left_bottom() - Vec2::Y, Vec2::new(rect.width(), 30.));
            if !message.is_empty() {
                let bg = match severity {
                    1 => themed(
                        "inputValidation.infoBackground",
                        Color32::from_rgb(6, 59, 73),
                    ),
                    2 => themed(
                        "inputValidation.warningBackground",
                        Color32::from_rgb(53, 42, 5),
                    ),
                    _ => themed(
                        "inputValidation.errorBackground",
                        Color32::from_rgb(57, 29, 29),
                    ),
                };
                p.rect_filled(r, 0, bg);
                p.rect_stroke(r, 0, Stroke::new(1., border), StrokeKind::Inside);
                label(
                    &p,
                    r.translate(-Vec2::Y * 2.).shrink2(Vec2::new(6., 0.)),
                    message,
                    font(13.),
                    FG(),
                );
            } else {
                let prompt = string(&self.options["prompt"]);
                let suffix = "Press 'Enter' to confirm or 'Escape' to cancel";
                let text = if self.pick {
                    prompt.to_owned()
                } else if prompt.is_empty() {
                    suffix.to_owned()
                } else {
                    format!("{prompt} ({suffix})")
                };
                label(
                    &p,
                    r.translate(-Vec2::Y * 2.).shrink2(Vec2::new(5., 0.)),
                    &text,
                    font(13.),
                    FG(),
                );
            }
        }
        if self.select_text {
            self.select_text = false;
            let mut state = egui::text_edit::TextEditState::default();
            state.cursor.set_char_range(Some(self.input_selection()));
            state.store(ui.ctx(), id);
        }
        let mut edit = rect.shrink2(Vec2::new(7., 3.));
        edit.max.x = (edit.right() - badge).max(edit.min.x + 1.);
        if enabled {
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
        let hint = egui::RichText::new(string(&self.options["placeholder"]))
            .font(font(13.))
            .color(FG_DIM());
        let changed = ui
            .scope_builder(
                UiBuilder::new()
                    .max_rect(edit)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.set_clip_rect(edit);
                    ui.add_enabled(
                        enabled,
                        egui::TextEdit::singleline(&mut self.value)
                            .password(self.options["password"] == true)
                            .id(id)
                            .frame(Frame::NONE)
                            .margin(Margin::ZERO)
                            .font(font(13.))
                            .text_color(FG())
                            .hint_text(hint)
                            .desired_width(edit.width()),
                    )
                    .changed()
                },
            )
            .inner;
        if changed {
            self.list_focus = false;
            if self.pick {
                self.active = None;
                self.changed = true;
                self.filter();
                self.scroll = 0.;
            } else {
                self.options["validationMessage"] = Value::Null;
            }
            if self.changed && self.active.is_none() {
                self.send(app, "active", json!({"indices":[]}));
                self.changed = false;
            }
            self.send(app, "value", json!({"value":self.value}));
            ui.ctx().request_repaint();
        }
        accept
    }

    fn keys(&mut self, ui: &Ui, app: &mut VSCodeClone, page: usize) {
        let mut toggle = false;
        let mut nav = None;
        ui.input_mut(|input| {
            input.events.retain(|event| {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                {
                    match key {
                        Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown => {
                            nav = Some(*key)
                        }
                        Key::Home | Key::End if modifiers.command || modifiers.ctrl => {
                            nav = Some(*key)
                        }
                        Key::Tab => {
                            nav = Some(if modifiers.shift {
                                Key::ArrowUp
                            } else {
                                Key::ArrowDown
                            })
                        }
                        Key::Space if self.many() && self.list_focus => toggle = true,
                        _ => return true,
                    }
                    return false;
                }
                !(toggle && matches!(event,egui::Event::Text(t) if t==" "))
            });
        });
        if let Some(key) = nav {
            self.navigate(key, page);
        }
        if toggle && let Some(item) = self.active {
            self.toggle(item);
            self.send(app, "selection", json!({"indices":self.selected}));
        }
    }
    fn results(&mut self, app: &mut VSCodeClone, ui: &mut Ui, id: egui::Id, port: Rect) -> bool {
        let enabled = self.enabled();
        let p = ui.painter().with_clip_rect(port);
        let items = array(&self.options["items"]);
        if self.rows.is_empty() && self.options["busy"] != true {
            label(
                &p,
                port.shrink2(Vec2::new(9., 0.)),
                "No results found.",
                font(13.),
                FG(),
            );
        }
        if self.reveal {
            self.reveal = false;
            if let Some(r) = self.rows.iter().find(|r| Some(r.item) == self.active) {
                self.scroll = self.scroll.max(r.y + r.height - port.height()).min(r.y);
            }
        }
        if ui.rect_contains_pointer(port) {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.scroll = self.scroll.clamp(0., (self.height - port.height()).max(0.));
        let first = self
            .rows
            .partition_point(|row| row.y + row.height <= self.scroll);
        let mut click = None;
        let mut button_click = false;
        for row in &self.rows[first..] {
            let i = row.item;
            let r = Rect::from_min_size(
                port.min + Vec2::Y * (row.y - self.scroll).round(),
                Vec2::new(port.width(), row.height),
            );
            if r.top() > port.bottom() {
                break;
            }
            let hover = ui.rect_contains_pointer(r.intersect(port));
            let selected = Some(i) == self.active;
            let item = &items[i];
            let dim = if selected { Color32::WHITE } else { FG_DIM() };
            let fg = if selected { Color32::WHITE } else { FG() };
            if selected {
                p.rect_filled(
                    r,
                    4,
                    themed(
                        "quickInputList.focusBackground",
                        themed("list.activeSelectionBackground", BUTTON()),
                    ),
                );
            } else if hover {
                p.rect_filled(r, 4, HOVER());
            }
            if row.group.is_some() && row.y > 0. && !selected {
                p.hline(r.x_range(), r.top(), Stroke::new(1., BORDER()));
            }
            let mut right = r.right() - 4.;
            let mut left = r.left() + 9.;
            if let Some(group) = row.group {
                let label = string(&items[group]["label"]);
                p.text(
                    Pos2::new(right, r.center().y),
                    Align2::RIGHT_CENTER,
                    label,
                    font(11.),
                    dim,
                );
                right -= text_width(&p, label, font(11.)) + 8.;
            }
            if self.many() {
                check(
                    &p,
                    r.left_top() + Vec2::splat(11.5),
                    self.selected.contains(&i),
                );
                left += 15.;
            }
            if selected || hover {
                for (j, spec) in array(&item["buttons"]).iter().enumerate().rev() {
                    let at = Pos2::new(right - 10., r.top() + 11.);
                    if port.contains(at) && button(ui, id.with(("item", i, j)), at, spec, enabled) {
                        button_click = true;
                        self.send(app, "itemButton", json!({"item":i,"button":j}));
                    }
                    right -= 22.;
                }
            }
            let hit = ui.interact(
                Rect::from_min_max(r.min, Pos2::new(right.max(left), r.bottom())).intersect(port),
                id.with(("row", i)),
                Sense::click(),
            );
            if hit.clicked() && enabled {
                click = Some(i);
            }
            let mut line = Rect::from_min_max(
                Pos2::new(left, r.top() - 1.),
                Pos2::new(right, r.top() + ROW - 1.),
            );
            let mut name = codicon_markup(string(&item["label"]));
            let icon = string(&item["icon"]);
            if let Some(first) = name
                .chars()
                .next()
                .filter(|c| ('\u{e000}'..='\u{f8ff}').contains(c))
            {
                label(&p, line, &first.to_string(), font(16.), fg);
                line.min.x += 20.;
                name = name[first.len_utf8()..].trim_start().to_owned();
            } else if !icon.is_empty() {
                let glyph = codicon_markup(&format!("$({icon})"));
                label(&p, line, &glyph, font(16.), fg);
                line.min.x += 20.;
            }
            let x = picker::match_label(&p, line, &name, self.value.trim(), fg, selected);
            line.min.x = x + 6.;
            let desc = codicon_markup(string(&item["description"]));
            let query = if self.options["matchOnDescription"] == true {
                self.value.trim()
            } else {
                ""
            };
            picker::match_label(&p, line, &desc, query, dim, selected);
            if row.height > ROW {
                let detail = Rect::from_min_max(
                    Pos2::new(left, r.top() + 17.),
                    Pos2::new(right, r.bottom() - 3.),
                );
                let query = if self.options["matchOnDetail"] == true {
                    self.value.trim()
                } else {
                    ""
                };
                picker::match_label(
                    &p,
                    detail,
                    &codicon_markup(string(&item["detail"])),
                    query,
                    dim,
                    selected,
                );
            }
        }
        scrollbar(ui, id.with("scroll"), port, self.height, &mut self.scroll);
        if !button_click && let Some(item) = click {
            self.set_active(Some(item));
            if self.many() {
                self.toggle(item);
                self.send(app, "selection", json!({"indices":self.selected}));
            } else {
                return true;
            }
        }
        false
    }

    pub(super) fn draw(&mut self, app: &mut VSCodeClone, ui: &mut Ui, root: Rect) -> bool {
        let ctx = ui.ctx().clone();
        let id = egui::Id::unique(("extension-input", &self.owner, self.id));
        let first = std::mem::take(&mut self.first);
        let title = self.title();
        let buttons = array(&self.options["buttons"]);
        let header = if !title.is_empty()
            || buttons
                .iter()
                .any(|b| index(&b["location"]).unwrap_or(1) == 1)
        {
            26.
        } else {
            0.
        };
        let prompt = if !self.pick || !string(&self.options["prompt"]).is_empty() {
            28.
        } else {
            0.
        };
        let top = header + 38. + prompt;
        let rows = if self.pick { self.height.max(ROW) } else { 0. };
        let max = (root.height() * 0.45)
            .max(top + ROW + 8.)
            .min(root.height() - 10.);
        let size = Vec2::new(
            602_f32.min((root.width() - 12.).max(80.)),
            (top + rows + if self.pick { 8. } else { 0. }).min(max),
        );
        let area = Rect::from_min_size(
            Pos2::new(
                (root.center().x - size.x / 2.).round() + 1.,
                app.picker_top(root, size.y),
            ),
            size,
        );
        let port = Rect::from_min_max(area.min + Vec2::new(7., top), area.max - Vec2::new(7., 8.));
        let ignore_out = self.options["ignoreFocusOut"] == true
            || !app.custom_setting("workbench.quickOpen.closeOnFocusLost", true);
        if !first
            && ui.input(|i| {
                i.key_pressed(Key::Escape)
                    || (!ignore_out
                        && (!i.focused
                            || i.pointer.any_pressed()
                                && i.pointer
                                    .interact_pos()
                                    .is_some_and(|point| !area.contains(point))))
            })
        {
            return false;
        }
        let mut accept = !first && ui.input(|i| i.key_pressed(Key::Enter));
        let p = ui.painter().clone();
        ui.interact(root, id.with("backdrop"), Sense::click());
        popup(&p, area);
        p.rect_filled(
            area.shrink(1.),
            7,
            themed("quickInput.background", PANEL_ALT()),
        );
        if header > 0. {
            let center = area.center_top() + Vec2::Y * 14.;
            let mut left = area.left() + 15.;
            let mut right = area.right() - 15.;
            for (i, spec) in buttons.iter().enumerate().rev() {
                if matches!(index(&spec["location"]), Some(2 | 3)) {
                    continue;
                }
                let x = if spec["back"] == true {
                    left += 23.;
                    left - 23.
                } else {
                    right -= 23.;
                    right + 23.
                };
                if button(
                    ui,
                    id.with(("btn", i)),
                    Pos2::new(x, center.y),
                    spec,
                    self.enabled(),
                ) {
                    self.send(app, "button", json!({"button":i}));
                }
            }
            p.with_clip_rect(Rect::from_min_max(
                Pos2::new(left, area.top()),
                Pos2::new(right, area.top() + header + 4.),
            ))
            .text(center, Align2::CENTER_CENTER, title, font(13.), FG());
        }
        if self.pick && !first && self.enabled() {
            self.keys(ui, app, (port.height() / ROW).max(1.) as usize);
        }
        let input = Rect::from_min_size(
            area.min + Vec2::new(7., 7. + header),
            Vec2::new(area.width() - 14., 25.),
        );
        accept |= self.field(app, ui, id, input);
        if self.options["busy"] == true {
            let progress = ui.input(|i| (i.time * 0.8).fract() as f32);
            let x = input.left() + (input.width() - 80.) * progress;
            p.hline(x..=x + 80., input.bottom() + 2., Stroke::new(2., ACCENT()));
            ctx.request_repaint();
        }
        if self.pick && port.is_positive() {
            accept |= self.results(app, ui, id, port);
        }
        if self.changed {
            self.changed = false;
            self.send(
                app,
                "active",
                json!({"indices":self.active.into_iter().collect::<Vec<_>>()}),
            );
        }
        if accept && self.enabled() && (!self.pick || self.many() || self.active.is_some()) {
            let (message, severity) = self.validation();
            if message.is_empty() || severity != 3 {
                let indices = if self.many() {
                    self.selected.iter().copied().collect::<Vec<_>>()
                } else {
                    self.active.into_iter().collect()
                };
                self.send(app, "accept", json!({"indices":indices}));
            }
        }
        true
    }
}
