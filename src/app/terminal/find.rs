use super::*;
use controls::{search_field, tool_button};

fn id() -> egui::Id {
    egui::Id::unique("terminal-find")
}

#[derive(Default)]
pub(super) struct Search {
    pub open: bool,
    focus: bool,
    query: matching::Query,
    source: Option<(matching::Query, u64, u64)>,
    ranges: Vec<(Point, Point)>,
    current: usize,
    error: String,
    direction: i8,
    resume: Option<i32>,
}

fn reveal(term: &mut Screen, point: Point) {
    let row = point.line.0 + term.grid().display_offset() as i32;
    let height = term.screen_lines() as i32;
    if row < 3.min(height / 2) || row >= height {
        term.scroll_display(Scroll::Delta(height / 2 - row));
    }
}

impl Search {
    pub fn close(&mut self) {
        self.open = false;
        self.source = None;
        self.focus = false;
        self.direction = 0;
        self.resume = None;
        self.ranges.clear();
    }
    pub fn highlight(&self, point: Point) -> Option<bool> {
        if !self.open {
            return None;
        }
        let i = self.ranges.partition_point(|r| r.1 < point);
        self.ranges
            .get(i)
            .filter(|r| r.0 <= point)
            .map(|_| i == self.current)
    }
    pub fn keys(&mut self, ctx: &egui::Context) {
        let mut close = false;
        ctx.input_mut(|input| {
            input.events.retain(|e| {
                if let egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    ..
                } = e
                {
                    match *key {
                        Key::Enter | Key::F3 => {
                            self.direction = if modifiers.shift { -1 } else { 1 }
                        }
                        Key::Escape => close = true,
                        Key::C if modifiers.alt => self.query.case_sensitive ^= true,
                        Key::W if modifiers.alt => self.query.whole ^= true,
                        Key::R if modifiers.alt => self.query.regex ^= true,
                        Key::F if modifiers.ctrl || modifiers.command => self.focus = true,
                        _ => return true,
                    }
                    return false;
                }
                true
            });
        });
        if close {
            self.close();
            ctx.memory_mut(|m| m.surrender_focus(id()));
        }
    }

    /// One line can span multiple physical rows. Search logical lines and
    /// keep the positions of each character in the original terminal grid.
    fn scan(&mut self, s: &mut Session) -> bool {
        let term = &mut s.term;
        let changed = self.source.as_ref().is_none_or(|(query, id, revision)| {
            *query != self.query || *id != s.id || *revision != s.revision
        });
        if changed {
            self.error.clear();
            self.ranges.clear();
            self.source = Some((self.query.clone(), s.id, s.revision));
            self.current = 0;
            self.resume = (!self.query.text.is_empty()).then(|| term.topmost_line().0);
        }
        if let Some(first) = self.resume {
            self.resume = None;
            let pattern = match self.query.compile() {
                Ok(v) => v,
                Err(e) => {
                    self.error = e;
                    return false;
                }
            };
            let mut text = String::new();
            let mut map = Vec::new();
            let height = term.screen_lines() as i32;
            for row in first..height {
                let (part, indices) = screen::text_row(term, row);
                let n = text.len();
                map.extend(
                    indices
                        .into_iter()
                        .map(|(i, col)| (n + i, Point::new(Line(row), col))),
                );
                text.push_str(&part);
                if row + 1 < height
                    && term.grid()[Line(row)][term.last_column()]
                        .flags
                        .contains(Flags::WRAPLINE)
                    && text.len() < 65536
                {
                    continue;
                }
                for hit in pattern.ranges(&text).filter(|r| !r.is_empty()) {
                    let from = map
                        .partition_point(|(i, _)| *i <= hit.start)
                        .saturating_sub(1);
                    let to = map.partition_point(|(i, _)| *i < hit.end).saturating_sub(1);
                    if let (Some((_, a)), Some((_, b))) = (map.get(from), map.get(to)) {
                        self.ranges.push((*a, *b));
                    }
                    if self.ranges.len() >= 100_000 {
                        break;
                    }
                }
                if self.ranges.len() >= 100_000 {
                    break;
                }
                text.clear();
                map.clear();
                if row - first >= 1000 && row + 1 < height {
                    self.resume = Some(row + 1);
                    break;
                }
            }
            if self.resume.is_some() {
                return true;
            }
            self.current = self.ranges.len().saturating_sub(1);
            if let Some((at, _)) = self.ranges.get(self.current) {
                reveal(term, *at);
            }
        }
        if self.direction != 0 {
            let n = self.ranges.len();
            if n > 0 {
                self.current = if self.direction < 0 {
                    (self.current + n - 1) % n
                } else {
                    (self.current + 1) % n
                };
                reveal(term, self.ranges[self.current].0);
            }
            self.direction = 0;
        }
        false
    }

    pub fn rect(body: Rect) -> Rect {
        let width = (body.width() - 24.).clamp(10., 268.);
        let right = (body.right() - 29.).max(body.left() + width);
        Rect::from_min_size(Pos2::new(right - width, body.top()), Vec2::new(width, 36.))
    }
    pub fn draw(&mut self, ui: &mut Ui, body: Rect, s: &mut Session) {
        if !self.open {
            return;
        }
        let popup = Self::rect(body);
        let p = ui.painter().clone();
        controls::popup(&p, popup);
        let y = popup.center().y;
        let x = popup.right();
        let nav = popup.width() >= 165.;
        let options = popup.width() >= 224.;
        let field = Rect::from_min_max(
            popup.min + Vec2::splat(5.),
            popup.max - Vec2::new(if nav { 75. } else { 28. }, 5.),
        );
        if field.width() > 20. {
            let focus = std::mem::take(&mut self.focus);
            search_field(
                ui,
                field,
                &mut self.query.text,
                id(),
                "Find",
                if options { 68. } else { 6. },
                focus,
                &self.error,
            );
            if options {
                for (i, (glyph, title, active)) in [
                    (
                        icons::CASE_SENSITIVE,
                        "Match Case (Alt+C)",
                        self.query.case_sensitive,
                    ),
                    (
                        icons::WHOLE_WORD,
                        "Match Whole Word (Alt+W)",
                        self.query.whole,
                    ),
                    (
                        icons::REGEX,
                        "Use Regular Expression (Alt+R)",
                        self.query.regex,
                    ),
                ]
                .iter()
                .enumerate()
                {
                    if tool_button(
                        ui,
                        Pos2::new(field.right() - 57. + 22. * i as f32, y),
                        *glyph,
                        title,
                        *active,
                        true,
                    ) {
                        match i {
                            0 => self.query.case_sensitive ^= true,
                            1 => self.query.whole ^= true,
                            _ => self.query.regex ^= true,
                        }
                        ui.memory_mut(|m| m.request_focus(id()));
                    }
                }
            }
        }
        if nav {
            for (dx, icon, tip, direction) in [
                (61., icons::ARROW_UP, "Previous Match (Shift+Enter)", -1),
                (38., icons::ARROW_DOWN, "Next Match (Enter)", 1),
            ] {
                if tool_button(
                    ui,
                    Pos2::new(x - dx, y),
                    icon,
                    tip,
                    false,
                    !self.ranges.is_empty(),
                ) {
                    self.direction = direction;
                    ui.memory_mut(|m| m.request_focus(id()));
                }
            }
        }
        if tool_button(
            ui,
            Pos2::new(x - 14., y),
            icons::CLOSE,
            "Close (Escape)",
            false,
            true,
        ) {
            self.close();
            ui.memory_mut(|m| m.surrender_focus(id()));
            return;
        }
        let previous = self.current;
        let changed = self
            .source
            .as_ref()
            .is_none_or(|(query, _, revision)| *query != self.query || *revision != s.revision);
        if self.scan(s) || previous != self.current || changed {
            ui.ctx().request_repaint();
        }
        if !self.query.text.is_empty() && self.error.is_empty() {
            let count = if self.ranges.is_empty() {
                "No results".into()
            } else {
                format!("{} of {}", self.current + 1, self.ranges.len())
            };
            let w = controls::text_width(&p, &count, font(11.)) + 16.;
            let r = Rect::from_min_size(popup.left_bottom(), Vec2::new(w, 20.));
            p.rect_filled(r, 4, PANEL_ALT());
            p.text(
                r.center() - Vec2::Y,
                Align2::CENTER_CENTER,
                count,
                font(11.),
                if self.ranges.is_empty() {
                    Color32::from_rgb(244, 135, 113)
                } else {
                    FG()
                },
            );
        }
    }
}

impl VSCodeClone {
    pub(in crate::app) fn begin_terminal_find(&mut self, ctx: &egui::Context) {
        self.terminal_focused = true;
        let find = &mut self.terminals.find;
        if !find.open
            && let Some(selected) = self
                .terminals
                .sessions
                .get(self.active_terminal)
                .and_then(|s| s.term.selection_to_string())
                .filter(|s| !s.is_empty() && !s.contains('\n'))
        {
            find.query.text = selected;
        }
        find.open = true;
        find.focus = true;
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_wraps_through_scrollback_and_across_rows() {
        let mut s = Session::fixture();
        s.feed("早abcdefghijklmnopqhello\r\n1\r\n2\r\n3\r\n4\r\nHELLO\r\n".as_bytes());
        let mut f = Search::default();
        f.open = true;
        f.query.text = "hello".into();
        f.scan(&mut s);
        assert_eq!(f.ranges.len(), 2);
        let (a, b) = f.ranges[0];
        assert!(a.line < b.line);
        assert_eq!(a.column.0, 19);
        f.direction = -1;
        f.scan(&mut s);
        assert!(s.term.grid().display_offset() > 0);
        assert_eq!(f.highlight(b), Some(true));
        f.query.case_sensitive = true;
        f.scan(&mut s);
        assert_eq!(f.ranges.len(), 1);
        f.query.regex = true;
        f.query.text = "[".into();
        f.scan(&mut s);
        assert!(!f.error.is_empty());
    }
}
