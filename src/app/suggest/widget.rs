use super::*;
use controls::{label, popup, scrollbar, text_width};

fn glyph(kind: &str) -> (char, Color32) {
    let icon = match kind {
        "word" => icons::SYMBOL_TEXT,
        "keyword" => icons::SYMBOL_KEYWORD,
        "method" | "function" | "constructor" => icons::SYMBOL_METHOD,
        "value" | "variable" => icons::SYMBOL_VARIABLE,
        "class" => icons::SYMBOL_CLASS,
        "interface" => icons::SYMBOL_INTERFACE,
        "field" => icons::SYMBOL_FIELD,
        "property" => icons::SYMBOL_PROPERTY,
        "enum" => icons::SYMBOL_ENUM,
        "enum-member" => icons::SYMBOL_ENUM_MEMBER,
        "constant" => icons::SYMBOL_CONSTANT,
        "struct" => icons::SYMBOL_STRUCT,
        "module" => icons::SYMBOL_MODULE,
        "file" => icons::FILE,
        "folder" => icons::FOLDER,
        _ => icons::SYMBOL_SNIPPET,
    };
    let color = match kind {
        "method" | "function" | "constructor" => Color32::from_rgb(0xb1, 0x80, 0xd7),
        "field" | "variable" | "constant" | "interface" => Color32::from_rgb(0x75, 0xbe, 0xff),
        "class" | "enum" | "enum-member" | "event" | "struct" => {
            Color32::from_rgb(0xee, 0x9d, 0x28)
        }
        _ => FG(),
    };
    (icon, color)
}

fn highlight(p: &egui::Painter, row: Rect, name: &str, prefix: &str, selected: bool) {
    let hits = items::matches(name, prefix);
    let mut x = row.left();
    let mut previous = 0;
    let fg = if selected { Color32::WHITE } else { FG() };
    for (n, (start, c)) in name.char_indices().enumerate() {
        if !hits.contains(&n) {
            continue;
        }
        if x >= row.right() {
            return;
        }
        let before = &name[previous..start];
        p.text(
            Pos2::new(x, row.center().y),
            Align2::LEFT_CENTER,
            before,
            editor_mono(),
            fg,
        );
        x += text_width(p, before, editor_mono());
        previous = start + c.len_utf8();
        let part = &name[start..previous];
        p.text(
            Pos2::new(x, row.center().y),
            Align2::LEFT_CENTER,
            part,
            editor_mono_bold(),
            if selected {
                mix(ACCENT(), Color32::WHITE, 0.08)
            } else {
                FG()
            },
        );
        x += text_width(p, part, editor_mono_bold());
    }
    p.text(
        Pos2::new(x, row.center().y),
        Align2::LEFT_CENTER,
        &name[previous..],
        editor_mono(),
        fg,
    );
}

impl Session {
    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        at: Pos2,
        show_details: bool,
    ) -> (bool, bool) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let height = editor_line_height().max(15.);
        let no_items = self.items.is_empty();
        let width = (editor_font_size() * 30.85).round().clamp(280., 780.)
            * (if no_items { 0.5 } else { 1. });
        let width = width.min(rect.width() - 4.);
        let available_above = at.y - rect.top();
        let available_below = rect.bottom() - at.y - height;
        let count = self.items.len().clamp(1, 12);
        let above =
            count as f32 * height + 4. > available_below && available_above > available_below;
        let space = if above {
            available_above
        } else {
            available_below
        };
        self.rows = count.min(((space - 4.) / height).floor() as usize).max(1);
        if width < 55.
            || rect.height() < height + 4.
            || at.y + height < rect.top()
            || at.y >= rect.bottom()
        {
            self.bounds = None;
            return (false, false);
        }
        let h = self.rows as f32 * height + 4.;
        let x = at.x.floor().clamp(
            rect.left() + 2.,
            (rect.right() - width - 2.).max(rect.left() + 2.),
        );
        let y = if above { at.y - h } else { at.y + height };
        let bounds = Rect::from_min_size(
            Pos2::new(x, y.clamp(rect.top(), rect.bottom() - h)),
            Vec2::new(width, h),
        );
        self.bounds = Some(bounds);
        self.docs = None;
        popup(&p, bounds);
        let port = bounds.shrink(2.).translate(Vec2::new(0., -1.));
        if no_items {
            label(
                &p,
                port.shrink2(Vec2::new(21., 0.)),
                "No suggestions.",
                font(13.),
                EDITOR_FG(),
            );
            return (false, false);
        }
        if self.reveal {
            let top = self.selected as f32 * height;
            self.scroll = self.scroll.min(top).max(top + height - port.height());
            self.reveal = false;
        }
        let full = self.items.len() as f32 * height;
        self.scroll = self.scroll.clamp(0., (full - port.height()).max(0.));
        let mut click = false;
        let mut toggle = false;
        let painter = p.with_clip_rect(port);
        let first = (self.scroll / height).floor() as usize;
        let show_scroll = full > port.height();
        for index in first..(first + self.rows + 1).min(self.items.len()) {
            let item = &self.items[index];
            let y = port.top() + index as f32 * height - self.scroll;
            let row =
                Rect::from_min_size(Pos2::new(port.left(), y), Vec2::new(port.width(), height));
            let visible = row.intersect(port);
            if !visible.is_positive() {
                continue;
            }
            let response = ui.interact(
                visible,
                ui.scope_id().with(("suggestion", self.view, index)),
                Sense::click(),
            );
            let hover = response.hovered();
            let selected = index == self.selected;
            if selected {
                painter.rect_filled(row, 4, mix(PANEL_ALT(), FG(), 0.21));
                painter.rect_stroke(
                    row,
                    4,
                    Stroke::new(1., mix(PANEL_ALT(), ACCENT(), 0.78)),
                    StrokeKind::Inside,
                );
            } else if hover {
                painter.rect_filled(row, 4, HOVER());
            }
            let (icon, color) = glyph(item.kind);
            painter.text(
                row.left_center() + Vec2::new(9., 0.),
                Align2::CENTER_CENTER,
                icon.to_string(),
                font(16.),
                if selected && color == FG() {
                    Color32::WHITE
                } else {
                    color
                },
            );
            let mut name = row.translate(Vec2::new(0., 1.));
            name.min.x += 21.;
            name.max.x -= if show_scroll { 14. } else { 5. };
            let expandable =
                !item.documentation.is_empty() || !item.detail.is_empty() && item.resolve.is_some();
            if (hover || selected && show_details) && expandable {
                painter.text(
                    name.right_center() - Vec2::new(8., 0.),
                    Align2::CENTER_CENTER,
                    if show_details {
                        icons::CHEVRON_LEFT
                    } else {
                        icons::CHEVRON_RIGHT
                    }
                    .to_string(),
                    font(14.),
                    FG(),
                );
                name.max.x -= 18.;
            }
            if selected && !item.detail.is_empty() {
                let space =
                    (name.width() - text_width(&p, &item.label, editor_mono()) - 16.).max(0.);
                if space > 36. {
                    let mut detail = name;
                    detail.min.x = (detail.max.x - text_width(&p, &item.detail, mono(12.)) - 2.)
                        .max(name.right() - space);
                    label(&painter, detail, &item.detail, mono(12.), Color32::WHITE);
                    name.max.x = detail.left() - 8.;
                }
            }
            if name.is_positive() {
                highlight(
                    &painter.with_clip_rect(name.intersect(port)),
                    name,
                    &item.label,
                    &self.prefix,
                    selected,
                );
            }
            if response.clicked() {
                self.selected = index;
                if expandable
                    && response
                        .interact_pointer_pos()
                        .is_some_and(|pos| pos.x > row.right() - 25.)
                {
                    toggle = true;
                } else {
                    click = true;
                }
            }
        }
        scrollbar(
            ui,
            ui.scope_id().with(("suggestion-scroll", self.view)),
            port,
            full,
            &mut self.scroll,
        );
        if show_details {
            let item = &self.items[self.selected];
            let docs = if item.documentation.is_empty() {
                item.detail.clone()
            } else if item.detail.is_empty() {
                item.documentation.clone()
            } else {
                format!("{}\n{}", item.detail, item.documentation)
            };
            if !docs.trim().is_empty() {
                let width = 330.0f32.min(rect.width() - 4.);
                let text = p.layout(docs, font(13.), EDITOR_FG(), width - 20.);
                let h = (text.size().y + 18.).min(rect.height());
                let origin = if rect.right() - bounds.right() >= width + 3. {
                    bounds.right_top() + Vec2::new(3., 0.)
                } else if bounds.left() - rect.left() >= width + 3. {
                    bounds.left_top() - Vec2::new(width + 3., 0.)
                } else if rect.bottom() - bounds.bottom() >= h + 2. {
                    bounds.left_bottom() + Vec2::new(0., 2.)
                } else {
                    bounds.left_top() - Vec2::new(0., h + 2.)
                };
                let origin = Pos2::new(
                    origin.x.min(rect.right() - width),
                    origin.y.min(rect.bottom() - h),
                );
                let info = Rect::from_min_size(origin, Vec2::new(width, h));
                if info.top() >= rect.top() && !info.intersects(bounds) {
                    popup(&p, info);
                    p.with_clip_rect(info.shrink(6.)).galley(
                        origin + Vec2::new(10., 9.),
                        text,
                        EDITOR_FG(),
                    );
                    self.docs = Some(info);
                }
            }
        }
        (click, toggle)
    }
}
