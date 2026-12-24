use super::*;

#[derive(Default)]
pub(super) struct Mouse {
    pub last_selection: Option<(Point, Point)>,
    pressed: Option<u8>,
    last_cell: Option<Point>,
}

fn workbench_key(key: Key, m: egui::Modifiers) -> bool {
    if key == Key::F1 {
        return true;
    }
    if !(m.ctrl || m.command) || m.alt {
        return false;
    }
    matches!(
        key,
        Key::Backtick
            | Key::J
            | Key::B
            | Key::P
            | Key::Comma
            | Key::Tab
            | Key::Num1
            | Key::Num2
            | Key::Plus
            | Key::Equals
            | Key::Minus
            | Key::Num0
    ) || (m.shift
        && matches!(
            key,
            Key::M | Key::U | Key::Y | Key::E | Key::F | Key::G | Key::D | Key::X | Key::Num5
        ))
}

fn encode(key: Key, m: egui::Modifiers, app_cursor: bool) -> Vec<u8> {
    let ctrl = m.ctrl || m.command;
    let modifier = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(ctrl);
    let final_byte = match key {
        Key::ArrowUp => 'A',
        Key::ArrowDown => 'B',
        Key::ArrowRight => 'C',
        Key::ArrowLeft => 'D',
        Key::Home => 'H',
        Key::End => 'F',
        Key::F1 => 'P',
        Key::F2 => 'Q',
        Key::F3 => 'R',
        Key::F4 => 'S',
        _ => '\0',
    };
    if final_byte != '\0' {
        return if modifier > 1 {
            format!("\x1b[1;{modifier}{final_byte}")
        } else if app_cursor || matches!(key, Key::F1 | Key::F2 | Key::F3 | Key::F4) {
            format!("\x1bO{final_byte}")
        } else {
            format!("\x1b[{final_byte}")
        }
        .into_bytes();
    }
    let tilde = match key {
        Key::Insert => 2,
        Key::Delete => 3,
        Key::PageUp => 5,
        Key::PageDown => 6,
        Key::F5 => 15,
        Key::F6 => 17,
        Key::F7 => 18,
        Key::F8 => 19,
        Key::F9 => 20,
        Key::F10 => 21,
        Key::F11 => 23,
        Key::F12 => 24,
        _ => 0,
    };
    if tilde != 0 {
        return if modifier > 1 {
            format!("\x1b[{tilde};{modifier}~")
        } else {
            format!("\x1b[{tilde}~")
        }
        .into_bytes();
    }
    let value = match key {
        Key::Enter => 13,
        Key::Escape => 27,
        Key::Backspace if ctrl => 23,
        Key::Backspace => 127,
        Key::Tab if m.shift => return b"\x1b[Z".to_vec(),
        Key::Tab => 9,
        Key::Space if ctrl => 0,
        Key::OpenBracket if ctrl => 27,
        Key::Backslash if ctrl => 28,
        Key::CloseBracket if ctrl => 29,
        Key::Num6 if ctrl => 30,
        Key::Slash | Key::Minus if ctrl => 31,
        _ if ctrl || m.alt => {
            let name = key.name().as_bytes();
            if name.len() != 1 || !name[0].is_ascii_alphabetic() {
                return Vec::new();
            }
            if ctrl {
                name[0].to_ascii_uppercase() - b'@'
            } else if m.shift {
                name[0].to_ascii_uppercase()
            } else {
                name[0].to_ascii_lowercase()
            }
        }
        _ => return Vec::new(),
    };
    if m.alt { vec![27, value] } else { vec![value] }
}

fn paste(text: &str, bracketed: bool) -> Vec<u8> {
    let content = text
        .replace("\r\n", "\n")
        .replace(['\x1b', '\u{9b}'], "")
        .replace('\n', "\r");
    if bracketed {
        format!("\x1b[200~{content}\x1b[201~").into_bytes()
    } else {
        content.into_bytes()
    }
}

impl Session {
    pub fn select_all(&mut self) {
        let mut sel = Selection::new(
            SelectionType::Simple,
            Point::new(self.term.topmost_line(), Column(0)),
            Side::Left,
        );
        sel.update(
            Point::new(self.term.bottommost_line(), self.term.last_column()),
            Side::Right,
        );
        self.term.selection = Some(sel);
    }
    fn extend_selection(&mut self, key: Key) {
        let p = self.term.grid().cursor.point;
        let (start, mut end) = self.input.last_selection.unwrap_or((p, p));
        match key {
            Key::ArrowLeft => end.column.0 = end.column.0.saturating_sub(1),
            Key::ArrowRight => end.column.0 = (end.column.0 + 1).min(self.term.columns() - 1),
            Key::ArrowUp => end.line.0 = (end.line.0 - 1).max(self.term.topmost_line().0),
            Key::ArrowDown => end.line.0 = (end.line.0 + 1).min(self.term.bottommost_line().0),
            Key::Home => end.column = Column(0),
            Key::End => end.column = self.term.last_column(),
            _ => return,
        }
        self.input.last_selection = Some((start, end));
        let mut sel = Selection::new(SelectionType::Simple, start, Side::Left);
        sel.update(end, Side::Left);
        self.term.selection = Some(sel);
        self.term.scroll_to_point(end);
    }
}

impl VSCodeClone {
    pub(in crate::app) fn terminal_overlay_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.terminals.menu.is_some() || self.terminals.rename.is_some() {
            return true;
        }
        if self.terminals.find.open && self.terminal_focused {
            let global=ctx.input(|i|i.events.iter().any(|e|matches!(e,egui::Event::Key{key,modifiers,pressed:true,..} if workbench_key(*key,*modifiers))));
            if global {
                return false;
            }
            self.terminals.find.keys(ctx);
            return true;
        }
        false
    }

    pub(super) fn request_paste(&mut self, ctx: &egui::Context, text: &str) {
        if text.is_empty() {
            return;
        }
        let Some(session) = self.terminals.sessions.get_mut(self.active_terminal) else {
            return;
        };
        let bracketed = session.term.mode().contains(TermMode::BRACKETED_PASTE);
        if !bracketed && text.contains(['\n', '\r']) {
            let pos = self.terminals.anchor;
            self.terminals.menu = Some((pos, view::Menu::Paste(session.id, text.to_owned())));
            self.mark_popup_open(ctx);
            return;
        }
        if !session.write(paste(text, bracketed)) {
            self.notify("The terminal could not accept the paste.");
        }
    }

    pub(super) fn paste_from_clipboard(&mut self, ctx: &egui::Context) {
        if let Ok(mut clipboard) = arboard::Clipboard::new()
            && let Ok(text) = clipboard.get_text()
        {
            self.request_paste(ctx, &text);
        }
    }
    pub(super) fn send_confirmed_paste(&mut self, id: u64, text: &str) {
        if let Some(s) = self
            .terminals
            .sessions
            .get_mut(self.active_terminal)
            .filter(|s| s.id == id)
        {
            s.write(paste(text, false));
        }
    }

    pub(super) fn copy_terminal_selection(&self, ctx: &egui::Context) -> bool {
        if let Some(text) = self
            .terminals
            .sessions
            .get(self.active_terminal)
            .and_then(|s| s.term.selection_to_string())
            .filter(|t| !t.is_empty())
        {
            ctx.copy_text(text);
            true
        } else {
            false
        }
    }

    /// Remove shell input before editor shortcuts or text widgets see it.
    /// The window backend emits clipboard events instead of key presses for
    /// some bindings. Handle both kinds without sending duplicate text.
    pub(in crate::app) fn terminal_keys(&mut self, ctx: &egui::Context) {
        let mut events = ctx.input_mut(|i| std::mem::take(&mut i.events));
        let mut captured = Vec::new();
        events.retain(|event| {
            let take = match event {
                egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    ..
                } => !controls::is_modifier(*key) && !workbench_key(*key, *modifiers),
                egui::Event::Copy
                | egui::Event::Cut
                | egui::Event::Text(_)
                | egui::Event::Paste(_) => true,
                _ => false,
            };
            if take {
                captured.push(event.clone());
            }
            !take
        });
        ctx.input_mut(|i| i.events = events);
        if captured.is_empty() {
            return;
        }
        if self.terminals.sessions.get(self.active_terminal).and_then(|s|s.task.as_ref()).is_some_and(|t|t.exit.is_some()) &&
            captured.iter().any(|e|matches!(e,egui::Event::Key{key,modifiers,..}if !modifiers.ctrl&&!modifiers.command&&!matches!(key,Key::ShiftLeft|Key::ShiftRight))) {
            self.kill_active_terminal();
            return;
        }
        let mut encoded = Vec::new();
        for (i, event) in captured.iter().enumerate() {
            let has_splits = self.terminals.split_active(self.active_terminal);
            let Some(session) = self.terminals.sessions.get_mut(self.active_terminal) else {
                break;
            };
            match event {
                egui::Event::Text(text) => encoded.extend_from_slice(text.as_bytes()),
                egui::Event::Cut => encoded.push(24),
                egui::Event::Copy => {
                    if !self.copy_terminal_selection(ctx) {
                        encoded.push(3);
                    }
                }
                egui::Event::Paste(text) => self.request_paste(ctx, text),
                egui::Event::Key {
                    key, modifiers: m, ..
                } => {
                    let ctrl = m.ctrl || m.command;
                    match *key {
                        Key::C if ctrl => {
                            if !self.copy_terminal_selection(ctx) && !m.shift {
                                encoded.push(3);
                            }
                        }
                        Key::V if ctrl => self.paste_from_clipboard(ctx),
                        Key::Insert if m.shift => self.paste_from_clipboard(ctx),
                        Key::Insert if ctrl => {
                            self.copy_terminal_selection(ctx);
                        }
                        Key::A if ctrl && m.shift => session.select_all(),
                        Key::F if ctrl && !m.alt => {
                            self.begin_terminal_find(ctx);
                            break;
                        }
                        Key::R if ctrl && m.alt => {
                            self.terminal_recent_menu(ctx);
                            break;
                        }
                        Key::PageUp | Key::PageDown if ctrl => {
                            if !encoded.is_empty() {
                                session.write(std::mem::take(&mut encoded));
                            }
                            self.step_terminal(ctx, *key == Key::PageDown, false);
                        }
                        Key::ArrowLeft | Key::ArrowUp | Key::ArrowDown | Key::ArrowRight
                            if m.alt
                                && !m.shift
                                && (cfg!(target_os = "macos") == ctrl)
                                && has_splits =>
                        {
                            if !encoded.is_empty() {
                                session.write(std::mem::take(&mut encoded));
                            }
                            self.step_terminal(
                                ctx,
                                matches!(*key, Key::ArrowRight | Key::ArrowDown),
                                true,
                            );
                        }
                        Key::PageUp | Key::PageDown if m.shift => {
                            session.term.scroll_display(if *key == Key::PageUp {
                                Scroll::PageUp
                            } else {
                                Scroll::PageDown
                            })
                        }
                        Key::Home | Key::End if ctrl && m.shift => {
                            session.term.scroll_display(if *key == Key::Home {
                                Scroll::Top
                            } else {
                                Scroll::Bottom
                            })
                        }
                        Key::Home
                        | Key::End
                        | Key::ArrowUp
                        | Key::ArrowDown
                        | Key::ArrowLeft
                        | Key::ArrowRight
                            if m.shift
                                && !ctrl
                                && !m.alt
                                && !session.term.mode().contains(TermMode::ALT_SCREEN) =>
                        {
                            session.extend_selection(*key)
                        }
                        Key::Escape if session.term.selection.is_some() => {
                            session.term.selection = None;
                            session.input.last_selection = None;
                        }
                        _ => {
                            if m.alt && matches!(captured.get(i + 1), Some(egui::Event::Text(_))) {
                                if !ctrl {
                                    encoded.push(27);
                                }
                            } else {
                                encoded.extend(encode(
                                    *key,
                                    *m,
                                    session.term.mode().contains(TermMode::APP_CURSOR),
                                ));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if !encoded.is_empty() {
            self.terminal_write_bytes(&encoded);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_sequences_and_ctrl_keys_are_encoded_once() {
        let ctrl = egui::Modifiers::CTRL;
        let plain = egui::Modifiers::NONE;
        assert_eq!(encode(Key::R, ctrl, false), [18]);
        assert_eq!(encode(Key::W, ctrl, false), [23]);
        assert_eq!(encode(Key::ArrowLeft, ctrl, false), b"\x1b[1;5D");
        assert_eq!(encode(Key::ArrowUp, plain, true), b"\x1bOA");
        assert_eq!(encode(Key::ArrowUp, plain, false), b"\x1b[A");
        assert_eq!(encode(Key::Tab, egui::Modifiers::SHIFT, false), b"\x1b[Z");
        assert_eq!(encode(Key::F5, plain, false), b"\x1b[15~");
        assert!(encode(Key::W, plain, false).is_empty());
    }
    #[test]
    fn paste_is_one_bracketed_sequence_even_with_embedded_delimiters() {
        assert_eq!(
            paste("first\r\nsecond\x1b[201~", true),
            b"\x1b[200~first\rsecond[201~\x1b[201~"
        );
    }
}
pub(super) enum Link {
    Url(String),
    File(PathBuf, Option<picker::Address>),
}
fn url_target(raw: &str) -> Option<Link> {
    let url = url::Url::parse(raw).ok()?;
    match url.scheme() {
        "http" | "https" if url.host().is_some() => Some(Link::Url(url.to_string())),
        "file" => url
            .to_file_path()
            .ok()
            .filter(|p| p.is_file())
            .map(|p| Link::File(p, None)),
        _ => None,
    }
}

fn link_at(session: &Session, point: Point) -> Option<((Point, Point), Link)> {
    let term = &session.term;
    let cell = &term.grid()[point];
    if let Some(link) = cell.hyperlink()
        && let Some(target) = url_target(link.uri())
    {
        let mut left = point;
        let mut right = point;
        while left.column.0 > 0
            && term.grid()[left.line][Column(left.column.0 - 1)].hyperlink() == Some(link.clone())
        {
            left.column.0 -= 1;
        }
        while right.column < term.last_column()
            && term.grid()[right.line][Column(right.column.0 + 1)].hyperlink() == Some(link.clone())
        {
            right.column.0 += 1;
        }
        return Some(((left, right), target));
    }
    let row = point.line.0;
    let mut first = row;
    let mut last = row;
    while first > term.topmost_line().0
        && row - first < 12
        && term.grid()[Line(first - 1)][term.last_column()]
            .flags
            .contains(Flags::WRAPLINE)
    {
        first -= 1;
    }
    while last < term.bottommost_line().0
        && last - row < 12
        && term.grid()[Line(last)][term.last_column()]
            .flags
            .contains(Flags::WRAPLINE)
    {
        last += 1;
    }
    let mut text = String::new();
    let mut map = Vec::new();
    for row in first..=last {
        let (part, indices) = screen::text_row(term, row);
        let n = text.len();
        map.extend(
            indices
                .into_iter()
                .map(|(byte, col)| (byte + n, Point::new(Line(row), col))),
        );
        text.push_str(&part);
    }
    let i = map.iter().position(|(_, p)| *p == point)?;
    let byte = map[i].0;
    let delim = |ch: char| ch.is_whitespace() || matches!(ch, '\'' | '"' | '<' | '>' | '\u{60}');
    let before = text[..byte].rsplit(delim).next()?;
    let after = text[byte..].split(delim).next()?;
    let start = byte - before.len();
    let raw = &text[start..byte + after.len()];
    let token = raw
        .trim_start_matches(['(', '[', '{'])
        .trim_end_matches(['.', ',', ';', ':', ')', ']', '}']);
    if token.is_empty() {
        return None;
    }
    let offset = start + raw.find(token)?;
    let left = map.get(map.partition_point(|v| v.0 < offset))?.1;
    let right = map
        .get(
            map.partition_point(|v| v.0 < offset + token.len())
                .saturating_sub(1),
        )?
        .1;
    if let Some(link) = url_target(token) {
        return Some(((left, right), link));
    }
    let (file, at) = picker::path_address(token);
    let path = session.profile.cwd.join(file);
    path.is_file()
        .then_some(((left, right), Link::File(path, at)))
}

fn mouse_bytes(
    mode: TermMode,
    point: Point,
    button: u8,
    release: bool,
    mods: egui::Modifiers,
) -> Vec<u8> {
    let x = point.column.0 + 1;
    let y = point.line.0.max(0) as usize + 1;
    let modifier = if mods.alt { 8 } else { 0 } + if mods.ctrl { 16 } else { 0 };
    if mode.contains(TermMode::SGR_MOUSE) {
        let suffix = if release { 'm' } else { 'M' };
        return format!("\x1b[<{};{x};{y}{suffix}", button + modifier).into_bytes();
    }
    let mut bytes = vec![
        27,
        b'[',
        b'M',
        32 + modifier + if release { 3 } else { button },
    ];
    for cell in [x, y] {
        if mode.contains(TermMode::UTF8_MOUSE) {
            let Some(c) = char::from_u32((32 + cell) as u32) else {
                return vec![];
            };
            bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        } else if cell < 224 {
            bytes.push(32 + cell as u8);
        } else {
            return Vec::new();
        }
    }
    bytes
}

#[derive(Default)]
pub(super) struct MouseAction {
    pub focus: bool,
    pub menu: Option<Pos2>,
    pub link: Option<(Point, Point)>,
    pub open: Option<Link>,
    pub copy: Option<String>,
}

impl Session {
    pub fn mouse(&mut self, ui: &mut Ui, g: screen::Geometry, copy_on_select: bool) -> MouseAction {
        let mut action = MouseAction::default();
        let region = Rect::from_min_max(g.body.min, g.body.max - Vec2::X * 10.);
        if !region.is_positive() {
            return action;
        }
        let r = ui.interact(
            region,
            ui.scope_id().with(("term-mouse", self.id)),
            Sense::click_and_drag(),
        );
        let mode = *self.term.mode();
        let offset = self.term.grid().display_offset();
        let modifiers = ui.input(|i| i.modifiers);
        let reporting = mode.intersects(TermMode::MOUSE_MODE) && !modifiers.shift;
        let at = |p| g.at(p, offset);
        if r.hovered() {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            let pos = ui.input(|i| i.pointer.hover_pos()).unwrap_or(g.origin);
            let (point, side) = at(pos);
            let _ = side;
            if !reporting {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
            if modifiers.ctrl
                && !reporting
                && let Some((range, link)) = link_at(self, point)
            {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                action.link = Some(range);
                if r.clicked() {
                    action.open = Some(link);
                }
            }
            self.scroll += delta / g.step.y;
            let lines = self.scroll.trunc().clamp(-100., 100.) as i32;
            self.scroll -= lines as f32;
            if lines != 0 {
                if reporting {
                    let wheel = mouse_bytes(
                        mode,
                        point,
                        if lines > 0 { 64 } else { 65 },
                        false,
                        modifiers,
                    );
                    self.write(wheel.repeat(lines.unsigned_abs() as usize));
                } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL)
                    && !modifiers.shift
                {
                    let key = if lines > 0 {
                        Key::ArrowUp
                    } else {
                        Key::ArrowDown
                    };
                    self.write(
                        encode(
                            key,
                            egui::Modifiers::NONE,
                            mode.contains(TermMode::APP_CURSOR),
                        )
                        .repeat(lines.unsigned_abs() as usize),
                    );
                } else {
                    self.term.scroll_display(Scroll::Delta(lines));
                }
            }
        }
        if reporting {
            for event in ui.input(|i| i.events.clone()) {
                match event {
                    egui::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers,
                        ..
                    } if region.contains(pos) || !pressed && self.input.pressed.is_some() => {
                        let button = match button {
                            egui::PointerButton::Primary => 0,
                            egui::PointerButton::Middle => 1,
                            egui::PointerButton::Secondary => 2,
                            _ => continue,
                        };
                        self.input.pressed = pressed.then_some(button);
                        action.focus = true;
                        self.write(mouse_bytes(mode, at(pos).0, button, !pressed, modifiers));
                    }
                    egui::Event::PointerMoved(pos)
                        if region.contains(pos)
                            && (mode.contains(TermMode::MOUSE_MOTION)
                                || mode.contains(TermMode::MOUSE_DRAG)
                                    && self.input.pressed.is_some()) =>
                    {
                        let point = at(pos).0;
                        if self.input.last_cell != Some(point) {
                            self.input.last_cell = Some(point);
                            self.write(mouse_bytes(
                                mode,
                                point,
                                self.input.pressed.unwrap_or(3) + 32,
                                false,
                                modifiers,
                            ));
                        }
                    }
                    _ => {}
                }
            }
            return action;
        }
        action.focus = r.clicked() || r.drag_started() || r.secondary_clicked();
        if r.secondary_clicked() {
            action.menu = r.interact_pointer_pos();
        }
        if let Some(pos) = r.interact_pointer_pos() {
            let (point, side) = at(pos);
            if r.triple_clicked() || r.double_clicked() {
                let ty = if r.triple_clicked() {
                    SelectionType::Lines
                } else {
                    SelectionType::Semantic
                };
                self.term.selection = Some(Selection::new(ty, point, side));
            } else if r.clicked() {
                if modifiers.shift
                    && let Some(selection) = &mut self.term.selection
                {
                    selection.update(point, side);
                } else {
                    self.term.selection = None;
                    self.input.last_selection = None;
                }
            }
            if r.drag_started() {
                let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
                let (p, side) = at(start);
                self.term.selection = Some(Selection::new(
                    if modifiers.alt {
                        SelectionType::Block
                    } else {
                        SelectionType::Simple
                    },
                    p,
                    side,
                ));
            }
            if r.dragged()
                && let Some(selection) = &mut self.term.selection
            {
                selection.update(point, side);
            }
        }
        if copy_on_select && (r.drag_stopped() || r.double_clicked() || r.triple_clicked()) {
            action.copy = self.term.selection_to_string();
        }
        action
    }
}

#[cfg(test)]
mod link_tests {
    use super::*;

    #[test]
    fn detects_wrapped_urls_and_keeps_file_locations() {
        let mut s = Session::fixture();
        s.feed(b"https://example.org/test\r\nnote.txt:2:3\r\n");
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("note.txt"), "abc\nxyz").unwrap();
        s.profile.cwd = root.path().to_owned();
        assert!(
            matches!(link_at(&s,Point::new(Line(1),Column(2))),Some((_,Link::Url(url))) if url=="https://example.org/test")
        );
        assert!(matches!(
            link_at(&s, Point::new(Line(2), Column(5))),
            Some((_, Link::File(_, Some(_))))
        ));
        assert!(url_target("javascript:alert(1)").is_none());
    }
    #[test]
    fn sgr_mouse_coordinates_are_not_limited_to_223_columns() {
        assert_eq!(
            mouse_bytes(
                TermMode::SGR_MOUSE,
                Point::new(Line(1), Column(300)),
                0,
                false,
                egui::Modifiers::NONE
            ),
            b"\x1b[<0;301;2M"
        );
    }
}
