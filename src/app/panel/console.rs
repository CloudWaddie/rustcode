//! The Debug Console receives arbitrary chunks from DAP and extensions.
//! Keep display severity separate from copyable text and join partial lines.
use super::*;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Level {
    Default,
    Info,
    Warning,
    Error,
    Input,
}
impl Level {
    pub(super) fn color(self) -> Color32 {
        match self {
            Self::Default => FG(),
            Self::Info => themed(
                "debugConsole.infoForeground",
                Color32::from_rgb(55, 148, 255),
            ),
            Self::Warning => themed(
                "debugConsole.warningForeground",
                Color32::from_rgb(204, 167, 0),
            ),
            Self::Error => themed(
                "debugConsole.errorForeground",
                Color32::from_rgb(244, 135, 113),
            ),
            Self::Input => themed("debugConsole.sourceForeground", FG_DIM()),
        }
    }
}
#[derive(Default)]
pub(in crate::app) struct Console {
    lines: VecDeque<(String, Level)>,
    partial: bool,
}
impl Console {
    fn insert(&mut self, text: String, level: Level) {
        self.lines.push_back((text, level));
        if self.lines.len() > 5500 {
            self.lines.drain(..500);
        }
    }
    pub(in crate::app) fn push(&mut self, text: String) {
        let level = if text.starts_with("> ") {
            Level::Input
        } else if text.starts_with("Error:") || text.starts_with("No active debug") {
            Level::Error
        } else {
            Level::Default
        };
        self.partial = false;
        self.insert(text, level);
    }
    pub(in crate::app) fn extend(&mut self, lines: impl Iterator<Item = String>) {
        for line in lines {
            self.push(line);
        }
    }
    pub(in crate::app) fn clear(&mut self) {
        self.lines.clear();
        self.partial = false;
    }
    pub(in crate::app) fn append(&mut self, category: &str, value: &str) {
        let level = match category {
            "stdout" | "info" => Level::Info,
            "stderr" | "error" => Level::Error,
            "console" | "warn" | "warning" => Level::Warning,
            _ => Level::Default,
        };
        for segment in value.split_inclusive('\n') {
            let end = segment.ends_with('\n');
            let text = segment.strip_suffix('\n').unwrap_or(segment);
            if self.partial
                && let Some((previous, last)) = self.lines.back_mut()
                && *last == level
                && previous.len() < 65536
            {
                previous.push_str(text);
            } else {
                self.insert(text.to_owned(), level);
            }
            self.partial = !end;
            if end
                && let Some((line, _)) = self.lines.back_mut()
                && line.ends_with('\r')
            {
                line.pop();
            }
        }
    }
    pub(super) fn filtered<'a>(&'a self, filter: &str) -> Vec<(&'a str, Option<Level>)> {
        let filter = filter.trim();
        let exclude = filter.starts_with('!');
        let needle = filter
            .strip_prefix(['!', '\\'])
            .unwrap_or(filter)
            .to_lowercase();
        self.lines
            .iter()
            .flat_map(|(line, level)| line.split('\n').map(move |s| (s, Some(*level))))
            .filter(|(line, _)| {
                needle.is_empty() || line.to_lowercase().contains(&needle) != exclude
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn console_preserves_severity_and_does_not_rejoin_unrelated_output() {
        let mut log = Console::default();
        log.append("stdout", "hello");
        log.append("stdout", " world\r");
        log.append("stdout", "\nsecond");
        log.append("stderr", "problem\n");
        log.append("console", "extension ");
        log.append("console", "output\n");
        assert_eq!(
            log.filtered("!SECOND"),
            vec![
                ("hello world", Some(Level::Info)),
                ("problem", Some(Level::Error)),
                ("extension output", Some(Level::Warning))
            ]
        );
        log.append("stdout", "old");
        log.clear();
        log.append("stdout", "new");
        assert_eq!(log.filtered(""), [("new", Some(Level::Info))]);
    }
}
