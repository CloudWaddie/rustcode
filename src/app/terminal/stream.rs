//! Extract prompt boundaries while leaving ANSI, alternate-screen and UTF-8
//! decoding to the terminal emulator. OSCs can span arbitrary PTY reads.
use super::*;

pub(super) struct Mark {
    pub row: i32,
    pub status: Option<i32>,
    pub prompt: String,
}

#[derive(Default)]
pub(super) struct Integration {
    pending: Vec<u8>,
    pub marks: Vec<Mark>,
    pub recent: Vec<String>,
    pub prompt: Option<Point>,
    prompt_width: usize,
}

fn find_osc(input: &[u8]) -> Option<usize> {
    input.windows(2).position(|w| w == b"\x1b]")
}
fn end_osc(input: &[u8]) -> Option<(usize, usize)> {
    for (i, &b) in input.iter().enumerate() {
        if b == 7 || b == 0x18 || b == 0x1a {
            return Some((i, i + 1));
        }
        if b == 27 && input.get(i + 1) == Some(&b'\\') {
            return Some((i, i + 2));
        }
    }
    None
}

impl Integration {
    pub fn clear(&mut self) {
        self.marks.clear();
        self.prompt = None;
    }

    pub fn feed(
        &mut self,
        data: &[u8],
        term: &mut Screen,
        parser: &mut Processor,
        cwd: &mut PathBuf,
    ) {
        let joined;
        let mut input = if self.pending.is_empty() {
            data
        } else {
            self.pending.extend_from_slice(data);
            joined = std::mem::take(&mut self.pending);
            &joined
        };
        loop {
            let Some(index) = find_osc(input) else {
                if input.last() == Some(&27) {
                    self.pending.push(27);
                    input = &input[..input.len() - 1];
                }
                parser.advance(term, input);
                break;
            };
            parser.advance(term, &input[..index]);
            input = &input[index..];
            let Some((size, consumed)) = end_osc(&input[2..]) else {
                if input.len() > 16384 {
                    parser.advance(term, input);
                } else {
                    self.pending.extend_from_slice(input);
                }
                break;
            };
            let bytes = &input[2..2 + size];
            let payload = std::str::from_utf8(bytes).unwrap_or_default();
            if let Some(message) = payload
                .strip_prefix("633;")
                .or_else(|| payload.strip_prefix("133;"))
            {
                self.event(term, message, cwd);
            } else if let Some(path) = payload.strip_prefix("1337;CurrentDir=") {
                set_dir(cwd, PathBuf::from(path));
            } else if let Some(uri) = payload.strip_prefix("7;") {
                if let Ok(url) = url::Url::parse(uri)
                    && url.scheme() == "file"
                    && let Ok(path) = url.to_file_path()
                {
                    set_dir(cwd, path);
                }
            } else {
                parser.advance(term, &input[..consumed + 2]);
            }
            input = &input[consumed + 2..];
        }
    }

    fn event(&mut self, term: &Screen, event: &str, cwd: &mut PathBuf) {
        let pos = term.grid().cursor.point;
        let (tag, rest) = event.split_once(';').unwrap_or((event, ""));
        match tag {
            "A" => self.prompt = None,
            "B" => {
                self.prompt = Some(pos);
                let mut first = pos.line.0;
                while first > term.topmost_line().0
                    && pos.line.0 - first < 256
                    && term.grid()[Line(first - 1)][term.last_column()]
                        .flags
                        .contains(Flags::WRAPLINE)
                {
                    first -= 1;
                }
                self.prompt_width = (pos.line.0 - first) as usize * term.columns()
                    + pos.column.0
                    + usize::from(term.grid().cursor.input_needs_wrap);
            }
            "C" => {
                let Some(_) = self.prompt.take() else {
                    return;
                };
                let mut row = pos.line.0.saturating_sub(i32::from(pos.column.0 == 0));
                row = row.max(term.topmost_line().0);
                let mut from = row;
                while from > term.topmost_line().0
                    && row - from < 256
                    && term.grid()[Line(from - 1)][term.last_column()]
                        .flags
                        .contains(Flags::WRAPLINE)
                {
                    from -= 1;
                }
                // A narrow pane can wrap both the prompt and the command.
                // Compute the start relative to the last logical input line,
                // since pressing Enter may have scrolled its grid position.
                let first_row = from + (self.prompt_width / term.columns()) as i32;
                if first_row > row {
                    return;
                }
                let first = Point::new(Line(first_row), Column(self.prompt_width % term.columns()));
                let last = Point::new(Line(row), term.last_column());
                let text = term.bounds_to_string(first, last);
                let text = text.trim();
                if !text.is_empty()
                    && text.len() <= 4096
                    && !text.contains(char::is_control)
                    && self.recent.last().map(String::as_str) != Some(text)
                {
                    self.recent.push(text.to_owned());
                    if self.recent.len() > 200 {
                        self.recent.remove(0);
                    }
                }
                let prompt = term.bounds_to_string(
                    Point::new(Line(from), Column(0)),
                    Point::new(Line(from), term.last_column()),
                );
                if !prompt.is_empty() {
                    self.marks.push(Mark {
                        row: from,
                        status: None,
                        prompt,
                    });
                    if self.marks.len() > 250 {
                        self.marks.remove(0);
                    }
                }
            }
            "D" => {
                if let Some(last) = self.marks.last_mut() {
                    last.status = rest.split(';').next().and_then(|n| n.parse().ok());
                }
            }
            "P" => {
                if let Some(value) = rest.strip_prefix("Cwd=") {
                    set_dir(cwd, PathBuf::from(value));
                }
            }
            _ => {}
        }
    }
}

fn set_dir(cwd: &mut PathBuf, path: PathBuf) {
    if path != *cwd && path.is_absolute() && path.is_dir() {
        *cwd = path;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_prompt_boundaries_including_a_split_escape_terminator() {
        let mut session = Session::fixture();
        let current = std::env::current_dir().unwrap();
        let text = format!(
            "\x1b]633;P;Cwd={}\x1b\\\x1b]633;A\x07$ \x1b]633;B\x07echo hi\r\n\x1b]633;C\x07hi\r\n\x1b]633;D;0\x07",
            current.display()
        );
        for byte in text.as_bytes() {
            session.feed(&[*byte]);
        }
        assert_eq!(session.profile.cwd, current);
        assert_eq!(session.stream.recent, ["echo hi"]);
        assert_eq!(session.stream.marks[0].status, Some(0));
        assert_eq!(session.term.grid()[Line(1)][Column(0)].c, 'h');
    }
    #[test]
    fn recent_commands_exclude_wrapped_prompts() {
        let mut session = Session::fixture();
        session.feed(b"\x1b]633;A\x07a long shell prompt in a folder$ \x1b]633;B\x07echo wide command\r\n\x1b]633;C\x07");
        assert_eq!(session.stream.recent, ["echo wide command"]);
    }
    #[test]
    fn preserves_ordinary_osc_and_split_utf8_text() {
        let mut session = Session::fixture();
        for byte in "\x1b]2;test\x07\x1b[32mRésumé\x1b[0m".as_bytes() {
            session.feed(&[*byte]);
        }
        assert_eq!(session.title, "test");
        assert_eq!(screen::visible_lines(&session.term)[0], "Résumé");
    }
}
