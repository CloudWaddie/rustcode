use super::*;
use controls::{focus_border, label, text_width, tool_button};

fn badge(p: &egui::Painter, r: Rect, n: usize) {
    let count = n.to_string();
    let size = Vec2::new((text_width(p, &count, font(11.)) + 10.).max(19.), 19.);
    let rect = Rect::from_center_size(r.right_center() - Vec2::X * (size.x * 0.5 + 12.), size);
    p.rect_filled(rect, 10, BADGE());
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        count,
        font(11.),
        Color32::WHITE,
    );
}
fn line(p: &egui::Painter, area: Rect, hit: &Hit, fg: Color32, sidebar: bool) {
    let p = p.with_clip_rect(area.intersect(p.clip_rect()));
    let x = area.left() + text_width(&p, &hit.text[..hit.highlight.start], font(13.));
    let w = text_width(&p, &hit.text[hit.highlight.clone()], font(13.));
    let mark = Rect::from_min_size(Pos2::new(x, area.center().y - 7.5), Vec2::new(w, 15.));
    p.rect_filled(mark, 0, mix(BG(), ACCENT(), 0.28));
    if sidebar {
        label(&p, area, &hit.text, font(13.), fg);
    } else {
        p.text(
            area.left_center(),
            Align2::LEFT_CENTER,
            &hit.text,
            font(13.),
            fg,
        );
    }
}

pub(super) fn draw_tree(
    ui: &mut Ui,
    port: Rect,
    result: &mut Results,
    focused: bool,
    icons_enabled: bool,
) -> Option<(Location, bool)> {
    let mut action = None;
    if !port.is_positive() {
        return action;
    }
    let sidebar = result.sidebar();
    let p = ui.painter().with_clip_rect(port.intersect(ui.clip_rect()));
    let tree = result.rows();
    let h = if sidebar { 22. } else { 23. };
    let height = h * tree.len() as f32;
    let id = ui.scope_id().with(("result-tree", sidebar));
    if result.reveal
        && let Some(i) = tree.iter().position(|r| *r == result.focus)
    {
        result.offset = result
            .offset
            .max((i + 1) as f32 * h - port.height())
            .min(i as f32 * h);
        result.reveal = false;
    }
    if ui.rect_contains_pointer(port) {
        let dy = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
        result.offset -= dy;
    }
    result.offset = result.offset.clamp(0., (height - port.height()).max(0.));
    let start = (result.offset / h).floor() as usize;
    let visible = (port.height() / h).ceil() as usize + 2;
    let mut remove = None;
    let mut chosen = None;
    let multiple = result.groups.len() > 1 || sidebar;
    for (i, row) in tree.into_iter().enumerate().skip(start).take(visible) {
        let r = Rect::from_min_size(
            Pos2::new(port.left(), port.top() + h * i as f32 - result.offset),
            Vec2::new(port.width(), h),
        );
        let visible_rect = r.intersect(port);
        if !visible_rect.is_positive() {
            continue;
        }
        let resp = ui.interact(visible_rect, id.with(i), Sense::click());
        let selected = result.focus == row;
        let hovered = resp.hovered();
        if selected || hovered {
            p.rect_filled(
                r.shrink2(Vec2::new(0., 0.35)),
                4,
                if selected && focused {
                    mix(BG(), ACCENT(), 0.18)
                } else {
                    HOVER()
                },
            );
        }
        if selected && focused {
            p.rect_stroke(r, 4, Stroke::new(1., focus_border()), StrokeKind::Inside);
        }
        let fg = FG();
        let show_remove = sidebar && (selected || hovered);
        let x = r.left() + if sidebar { 18. } else { 9. };
        let mut right = r.right() - if sidebar { 12. } else { 1. };
        if show_remove {
            right -= 20.;
            if tool_button(
                ui,
                r.right_center() - Vec2::X * 22.,
                icons::CLOSE,
                "Remove",
                false,
                true,
            ) {
                remove = Some(row);
            }
        }
        match row {
            Row::File(index) => {
                let group = &result.groups[index];
                let path = &result.hits[group.first].location.path;
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let icon = if group.expanded {
                    icons::CHEVRON_DOWN
                } else {
                    icons::CHEVRON_RIGHT
                };
                p.text(
                    Pos2::new(x + if sidebar { 0. } else { 9. }, r.center().y),
                    Align2::CENTER_CENTER,
                    icon.to_string(),
                    font(14.),
                    FG_DIM(),
                );
                if !sidebar {
                    badge(&p, r, group.count);
                    right -= 37.;
                }
                let mut left = x + 21.;
                if sidebar && icons_enabled {
                    let (glyph, color) = file_icon(&name);
                    p.text(
                        Pos2::new(left + 1., r.center().y),
                        Align2::CENTER_CENTER,
                        glyph.to_string(),
                        seti_font(18.),
                        color,
                    );
                    left += 14.;
                }
                label(
                    &p,
                    Rect::from_min_max(Pos2::new(left, r.top()), Pos2::new(right, r.bottom())),
                    &name,
                    font(13.),
                    FG(),
                );
                resp.clone().on_hover_text(path.display().to_string());
            }
            Row::Hit(index) => {
                let hit = &result.hits[index];
                if multiple {
                    let line_x = x + if sidebar { -1.5 } else { 7.5 };
                    p.vline(
                        line_x,
                        r.y_range(),
                        Stroke::new(1., mix(BG(), FG_DIM(), 0.54)),
                    );
                }
                let indent = if !multiple { 30. } else { 38. };
                let area = Rect::from_min_max(
                    Pos2::new(r.left() + indent, r.top()),
                    Pos2::new(right, r.bottom()),
                );
                line(&p, area, hit, fg, sidebar);
                resp.clone().on_hover_text(format!(
                    "{}:{}:{}",
                    hit.location.path.display(),
                    hit.location.line + 1,
                    hit.location.col + 1
                ));
            }
        }
        if (resp.clicked() || resp.double_clicked()) && remove.is_none() {
            chosen = Some(row);
            let side = ui.input(|i| i.modifiers.ctrl || i.modifiers.alt || i.modifiers.command);
            if let Row::Hit(n) = row
                && (resp.double_clicked() || side || sidebar)
            {
                action = Some((result.hits[n].location.clone(), side));
            }
        }
    }
    if let Some(row) = remove {
        result.remove(row);
    } else if let Some(row) = chosen {
        result.choose(row, true);
    }
    controls::scrollbar(ui, id.with("scroll"), port, height, &mut result.offset);
    action
}

impl VSCodeClone {
    pub(in crate::app) fn draw_references_sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        self.peek.side_rect = Some(rect);
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let enabled = self.peek.sidebar.is_some();
        let y = rect.top() + 16.;
        label(
            &p,
            Rect::from_min_max(
                Pos2::new(rect.left() + 13., rect.top()),
                Pos2::new(rect.right() - 82., rect.top() + 33.),
            ),
            "References",
            bold(13.),
            FG(),
        );
        let refresh = tool_button(
            ui,
            Pos2::new(rect.right() - 68., y),
            icons::REFRESH,
            "Refresh",
            false,
            self.peek.last.is_some(),
        );
        if tool_button(
            ui,
            Pos2::new(rect.right() - 41., y),
            icons::CLEAR_ALL,
            "Clear",
            false,
            enabled,
        ) {
            self.peek.sidebar = None;
            self.peek.last = None;
            self.peek.cancel_query();
            self.activity = Activity::Explorer;
            return;
        }
        if tool_button(
            ui,
            Pos2::new(rect.right() - 15., y),
            icons::COLLAPSE_ALL,
            "Collapse All",
            false,
            enabled,
        ) && let Some(result) = &mut self.peek.sidebar
        {
            for g in &mut result.groups {
                g.expanded = false;
            }
            result.focus = Row::File(0);
            result.reveal = true;
        }
        if refresh && let Some(query) = self.peek.last.clone() {
            self.begin_lookup(query);
        }
        let message = if let Some(result) = &self.peek.sidebar {
            let n = result.hits.len();
            let count = result.groups.len();
            format!(
                "{n} result{} in {count} file{}",
                if n == 1 { "" } else { "s" },
                if count == 1 { "" } else { "s" }
            )
        } else if self.peek.pending.is_some() {
            "Searching…".into()
        } else {
            self.peek
                .last
                .as_ref()
                .map_or_else(|| "No results".into(), |q| q.kind.empty(&q.word))
        };
        let desc = Rect::from_min_max(
            rect.left_top() + Vec2::new(19., 33.),
            rect.right_top() + Vec2::new(-7., 58.),
        );
        label(&p, desc, &message, font(13.), FG());
        let port = Rect::from_min_max(
            rect.left_top() + Vec2::new(5., 59.),
            rect.right_bottom() - Vec2::new(5., 3.),
        );
        let icons = self.str_setting("workbench.iconTheme", "vs-seti") != "none";
        if let Some(results) = &mut self.peek.sidebar {
            let action = draw_tree(ui, port, results, self.peek.side_focus, icons);
            if results.hits.is_empty() {
                self.peek.sidebar = None;
            }
            if let Some((hit, side)) = action {
                self.open_location(&hit, side, true);
            }
        }
    }
}
