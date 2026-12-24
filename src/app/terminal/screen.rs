use super::*;

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    pub body: Rect,
    pub origin: Pos2,
    pub step: Vec2,
    pub font: f32,
    pub size: Size,
}
impl Geometry {
    pub fn new(ui: &Ui, body: Rect, font: f32, line_height: f32) -> Self {
        let step = Vec2::new(
            ui.fonts_mut(|f| f.glyph_width(&mono(font), 'm')).max(1.),
            (font * 1.2 * line_height).round().max(1.),
        );
        let origin = body.min + Vec2::new(20., 8.);
        let size = Size {
            rows: ((body.height() - 8.) / step.y).floor().clamp(1., 1024.) as u16,
            cols: ((body.width() - 31.) / step.x).floor().clamp(2., 2048.) as u16,
            width: step.x.round() as u16,
            height: step.y as u16,
        };
        Self {
            body,
            origin,
            step,
            font,
            size,
        }
    }

    pub fn at(&self, pos: Pos2, offset: usize) -> (Point, Side) {
        let cell = (pos - self.origin) / self.step;
        let col = (cell.x.floor() as usize).min(self.size.columns() - 1);
        let row = (cell.y.floor() as usize).min(self.size.screen_lines() - 1);
        let side = if cell.x - col as f32 <= 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        (
            Point::new(Line(row as i32 - offset as i32), Column(col)),
            side,
        )
    }

    fn cell(&self, row: usize, col: usize, wide: bool) -> Rect {
        let start = self.origin + Vec2::new(col as f32 * self.step.x, row as f32 * self.step.y);
        Rect::from_min_max(
            start.round(),
            (start + self.step * Vec2::new(if wide { 2. } else { 1. }, 1.)).round(),
        )
    }
}

pub(super) fn indexed(index: usize) -> Color32 {
    let palette = [
        0x000000, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5, 0x666666,
        0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xffffff,
    ];
    match index {
        0..=15 => {
            let n = palette[index];
            let key = [
                "terminal.ansiBlack",
                "terminal.ansiRed",
                "terminal.ansiGreen",
                "terminal.ansiYellow",
                "terminal.ansiBlue",
                "terminal.ansiMagenta",
                "terminal.ansiCyan",
                "terminal.ansiWhite",
                "terminal.ansiBrightBlack",
                "terminal.ansiBrightRed",
                "terminal.ansiBrightGreen",
                "terminal.ansiBrightYellow",
                "terminal.ansiBrightBlue",
                "terminal.ansiBrightMagenta",
                "terminal.ansiBrightCyan",
                "terminal.ansiBrightWhite",
            ][index];
            themed(
                key,
                Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8),
            )
        }
        16..=231 => {
            let n = (index - 16) as u8;
            let val = |x| if x == 0 { 0 } else { 55 + 40 * x };
            Color32::from_rgb(val(n / 36), val(n / 6 % 6), val(n % 6))
        }
        232..=255 => Color32::from_gray(8 + (index - 232) as u8 * 10),
        i if i == NamedColor::Background as usize => {
            themed("terminal.background", themed("panel.background", BG()))
        }
        i if i == NamedColor::Cursor as usize => themed(
            "terminalCursor.foreground",
            indexed(NamedColor::Foreground as usize),
        ),
        i if i == NamedColor::Foreground as usize => themed(
            "terminal.foreground",
            if BG().r() > 140 {
                Color32::from_gray(51)
            } else {
                Color32::from_gray(204)
            },
        ),
        i if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&i) => {
            mix(BG(), indexed(i - NamedColor::DimBlack as usize), 0.66)
        }
        i if i == NamedColor::DimForeground as usize => FG_DIM(),
        _ => FG_BRIGHT(),
    }
}

fn color(term: &Screen, value: Color) -> Color32 {
    let index = match value {
        Color::Named(named) => named as usize,
        Color::Indexed(n) => n as usize,
        Color::Spec(rgb) => return Color32::from_rgb(rgb.r, rgb.g, rgb.b),
    };
    if let Some(rgb) = term.colors()[index] {
        Color32::from_rgb(rgb.r, rgb.g, rgb.b)
    } else {
        indexed(index)
    }
}

/// Keep a byte-to-cell map for matches and links. A combining mark belongs to
/// the preceding cell, while a wide glyph occupies two grid columns.
pub(super) fn text_row(term: &Screen, row: i32) -> (String, Vec<(usize, Column)>) {
    let mut text = String::new();
    let mut offsets = Vec::new();
    let line = &term.grid()[Line(row)];
    for col in 0..term.columns() {
        let cell = &line[Column(col)];
        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        offsets.push((text.len(), Column(col)));
        text.push(cell.c);
        if let Some(marks) = cell.zerowidth() {
            text.extend(marks);
        }
    }
    if !line[term.last_column()].flags.contains(Flags::WRAPLINE) {
        let n = text.trim_end_matches(' ').len();
        text.truncate(n);
        offsets.truncate(offsets.partition_point(|v| v.0 < n));
    }
    (text, offsets)
}

#[cfg(test)]
pub(super) fn visible_lines(term: &Screen) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for row in 0..term.screen_lines() as i32 {
        line.push_str(&text_row(term, row).0);
        if !term.grid()[Line(row)][term.last_column()]
            .flags
            .contains(Flags::WRAPLINE)
        {
            lines.push(std::mem::take(&mut line));
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Readline redraws an active command on SIGWINCH, erasing the *old*
/// number of physical rows first. Reflow only the completed output. Keep
/// enough empty rows for that erase sequence, otherwise it either leaves
/// an extra prompt or overwrites previous output when the pane grows.
pub(super) fn resize_readline(term: &mut Screen, size: Size) {
    let mut first = term.grid().cursor.point.line.0;
    let mut last = first;
    while first > 0
        && term.grid()[Line(first - 1)][term.last_column()]
            .flags
            .contains(Flags::WRAPLINE)
    {
        first -= 1;
    }
    while last < term.bottommost_line().0
        && term.grid()[Line(last)][term.last_column()]
            .flags
            .contains(Flags::WRAPLINE)
    {
        last += 1;
    }
    term.grid_mut().reset_region(Line(first)..=Line(last));
    let cursor = &mut term.grid_mut().cursor;
    cursor.point.column = Column(0);
    cursor.input_needs_wrap = false;
    // Empty space below the current command should absorb newly wrapped
    // lines before pushing any completed output into scrollback.
    if last < term.bottommost_line().0
        && (last + 1..=term.bottommost_line().0).all(|line| term.grid()[Line(line)].is_clear())
    {
        let used = Size {
            rows: last as u16 + 1,
            ..size
        };
        term.resize(used);
    }
    term.resize(size);
}

pub(super) struct Display<'a> {
    pub focused: bool,
    pub style: &'a str,
    pub blink: bool,
    pub find: Option<&'a find::Search>,
    pub link: Option<(Point, Point)>,
    pub integrate: bool,
}
pub(super) fn draw(ui: &mut Ui, g: Geometry, s: &Session, display: Display<'_>) {
    let p = ui
        .painter()
        .with_clip_rect(g.body.intersect(ui.clip_rect()));
    let term = &s.term;
    let background = color(term, Color::Named(NamedColor::Background));
    p.rect_filled(g.body, 0, background);
    let content = term.renderable_content();
    let offset = content.display_offset;
    let cursor = content.cursor.point;
    let cursor_color = indexed(NamedColor::Cursor as usize);
    let cursor_on =
        !display.blink || !display.focused || ui.input(|i| (i.time * 2.) as i64 % 2 == 0);
    let visible_cursor = cursor_on
        && term.mode().contains(TermMode::SHOW_CURSOR)
        && !s.task.as_ref().is_some_and(|t| t.exit.is_some());
    let mut cursor_rect = None;
    for indexed_cell in content.display_iter {
        let point = indexed_cell.point;
        let row = (point.line.0 + offset as i32) as usize;
        let col = point.column.0;
        let cell = indexed_cell.cell;
        let flags = cell.flags;
        let cursor_here = visible_cursor && point == cursor;
        let selected = content
            .selection
            .as_ref()
            .is_some_and(|sel| sel.contains(point));
        let found = display.find.and_then(|f| f.highlight(point));
        let link = display.link.is_some_and(|(a, b)| point >= a && point <= b);
        if cell.c == ' '
            && !cursor_here
            && !selected
            && !link
            && found.is_none()
            && flags.is_empty()
            && cell.bg == Color::Named(NamedColor::Background)
        {
            continue;
        }
        if flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let r = g.cell(row, col, flags.contains(Flags::WIDE_CHAR));
        let mut fg = color(term, cell.fg);
        let mut bg = color(term, cell.bg);
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if flags.contains(Flags::DIM) {
            fg = mix(bg, fg, 0.6);
        }
        if selected {
            bg = if display.focused {
                themed(
                    "terminal.selectionBackground",
                    Color32::from_rgb(38, 79, 120),
                )
            } else {
                ACTIVE()
            };
        }
        if let Some(current) = found {
            bg = if current {
                Color32::from_rgb(158, 90, 39)
            } else {
                Color32::from_rgb(94, 78, 28)
            };
        }
        if cursor_here {
            cursor_rect = Some(r);
            if display.focused && display.style == "block" {
                fg = themed("terminalCursor.background", background);
                bg = cursor_color;
            }
        }
        if bg != background {
            p.rect_filled(r, 0, bg);
        }
        if !flags.contains(Flags::HIDDEN) && cell.c != ' ' {
            let font = if flags.contains(Flags::BOLD) {
                mono_bold(g.font)
            } else {
                mono(g.font)
            };
            let mut text = cell.c.to_string();
            if let Some(extra) = cell.zerowidth() {
                text.extend(extra);
            }
            let mut job = egui::text::LayoutJob::simple_singleline(text, font, fg);
            job.sections[0].format.italics = flags.contains(Flags::ITALIC);
            let galley = p.layout_job(job);
            let pos = Pos2::new(r.left(), (r.center().y - galley.size().y / 2. - 2.).round());
            p.galley(pos, galley, fg);
        }
        if flags.intersects(Flags::ALL_UNDERLINES) || link {
            p.line_segment(
                [r.left_bottom() - Vec2::Y, r.right_bottom() - Vec2::Y],
                Stroke::new(1., fg),
            );
        }
        if flags.contains(Flags::STRIKEOUT) {
            p.line_segment([r.left_center(), r.right_center()], Stroke::new(1., fg));
        }
    }
    if let Some(r) = cursor_rect {
        if !display.focused {
            p.rect_stroke(r, 0, Stroke::new(1., cursor_color), StrokeKind::Inside);
        } else if display.style == "line" {
            p.rect_filled(
                Rect::from_min_size(r.min, Vec2::new(2., r.height())),
                0,
                cursor_color,
            );
        } else if display.style == "underline" {
            p.rect_filled(
                Rect::from_min_size(r.left_bottom() - Vec2::Y * 2., Vec2::new(r.width(), 2.)),
                0,
                cursor_color,
            );
        }
    }
    if display.integrate && !term.mode().contains(TermMode::ALT_SCREEN) {
        let dot =
            |row: i32| g.origin + Vec2::new(-10., (row as f32 + offset as f32 + 0.5) * g.step.y);
        if s.task.is_some() && term.columns() > 16 {
            for i in 0..g.size.rows as i32 {
                let row = i - offset as i32;
                if row >= term.topmost_line().0
                    && row < term.screen_lines() as i32
                    && term.grid()[Line(row)][Column(1)].c == '*'
                    && text_row(term, row).0.starts_with(" *  Executing task")
                {
                    p.circle_filled(dot(row), 4., ACCENT());
                }
            }
        }
        if let Some(prompt) = s.stream.prompt {
            let row = prompt.line.0.min(term.grid().cursor.point.line.0);
            p.circle_stroke(dot(row), 3.3, Stroke::new(1.5, mix(BG(), FG(), 0.33)));
        }
        for mark in s.stream.marks.iter().rev().take(g.size.rows as usize) {
            let row = mark.row;
            if row < -(offset as i32) || row + offset as i32 >= term.screen_lines() as i32 {
                continue;
            }
            let line = term.bounds_to_string(
                Point::new(Line(row), Column(0)),
                Point::new(Line(row), term.last_column()),
            );
            if line != mark.prompt {
                continue;
            }
            let color = match mark.status {
                None => FG_DIM(),
                Some(0) => Color32::from_rgb(0x37, 0x94, 0xff),
                Some(_) => Color32::from_rgb(0xf1, 0x4c, 0x4c),
            };
            p.circle_filled(dot(row), 3.5, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn readline_shrink_and_grow_keep_one_prompt_and_previous_output() {
        let mut s = Session::fixture();
        s.feed(b"before\r\nvery long prompt$ ab");
        let size = Size { cols: 10, ..s.size };
        resize_readline(&mut s.term, size);
        s.feed(b"\r\x1b[K\rvery long prompt$ ab");
        assert_eq!(
            &visible_lines(&s.term)[..2],
            ["before", "very long prompt$ ab"]
        );
        resize_readline(&mut s.term, s.size);
        s.feed(b"\r\x1b[K\r\x1b[A\x1b[K\rvery long prompt$ ab");
        assert_eq!(
            &visible_lines(&s.term)[..2],
            ["before", "very long prompt$ ab"]
        );
    }
    #[test]
    fn resize_reflows_history_without_truncating_text() {
        let mut s = Session::fixture();
        s.feed(b"abcdefghijklmnopqrstuvwxyz\r\n");
        s.resize(Size { cols: 10, ..s.size });
        let text = s.term.bounds_to_string(
            Point::new(s.term.topmost_line(), Column(0)),
            Point::new(s.term.bottommost_line(), s.term.last_column()),
        );
        assert!(text.starts_with("abcdefghijklmnopqrstuvwxyz"), "{text:?}");
    }
    #[test]
    fn unicode_positions_include_both_cells_of_wide_characters() {
        let mut s = Session::fixture();
        s.feed("e\u{301}好ab".as_bytes());
        let (line, map) = text_row(&s.term, 0);
        assert_eq!(line, "e\u{301}好ab");
        assert_eq!(
            map,
            vec![
                (0, Column(0)),
                (3, Column(1)),
                (6, Column(3)),
                (7, Column(4))
            ]
        );
    }
    #[test]
    fn ansi_color_cube_and_grayscale_cover_all_indexed_colors() {
        for i in 0..256 {
            let _ = indexed(i);
        }
        assert_eq!(indexed(196), Color32::RED);
        assert_eq!(indexed(255), Color32::from_gray(238));
    }
}
