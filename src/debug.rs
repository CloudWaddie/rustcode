use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::Receiver;

pub struct GdbMiClient {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<String>,
    next_token: u64,
}

impl GdbMiClient {
    pub fn spawn(
        program: &Path,
        args: &[String],
        cwd: &Path,
        breakpoints: &[(String, usize, String)],
        function_breakpoints: &[String],
        stop_at_entry: bool,
    ) -> Result<Self, String> {
        let mut command = crate::quiet_command("gdb");
        command
            .arg("-q")
            .arg("--interpreter=mi2")
            .arg("--nx")
            .arg("--args")
            .arg(program)
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|error| format!("gdb could not be started: {error}"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "gdb stdout unavailable".to_string())?;
        if let Some(stderr) = child.stderr.take() {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut line = String::new();
                while reader.read_line(&mut line).is_ok_and(|count| count > 0) {
                    line.clear();
                }
            });
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if tx
                            .send(line.trim_end_matches(['\r', '\n']).to_string())
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
        });
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "gdb stdin unavailable".to_string())?;
        let mut client = Self {
            child,
            stdin,
            rx,
            next_token: 0,
        };
        client.command("-gdb-set mi-async on");
        client.command("-gdb-set disable-randomization off");
        client.command("-gdb-set pagination off");
        client.command("-gdb-set print pretty on");
        client.command("-gdb-set confirm off");
        for (file, line, condition) in breakpoints {
            client.insert_breakpoint_with_condition(
                file,
                *line,
                if condition.is_empty() {
                    None
                } else {
                    Some(condition)
                },
            );
        }
        for function in function_breakpoints {
            client.command(&format!("-break-insert \"{}\"", mi_escape(function)));
        }
        if stop_at_entry {
            client.command("-break-insert -t main");
        }
        client.command("-exec-run");
        Ok(client)
    }

    pub fn command(&mut self, command: &str) -> u64 {
        self.next_token += 1;
        let token = self.next_token;
        let _ = writeln!(self.stdin, "{token}{command}");
        let _ = self.stdin.flush();
        token
    }

    pub fn continue_execution(&mut self) -> u64 {
        self.command("-exec-continue")
    }
    pub fn next(&mut self) -> u64 {
        self.command("-exec-next")
    }
    pub fn step(&mut self) -> u64 {
        self.command("-exec-step")
    }
    pub fn finish(&mut self) -> u64 {
        self.command("-exec-finish")
    }
    pub fn interrupt(&mut self) -> u64 {
        self.command("-exec-interrupt")
    }
    pub fn run_until(&mut self, file: &str, line: usize) -> u64 {
        self.command(&format!("-exec-until \"{}:{}\"", mi_escape(file), line))
    }
    pub fn stack_frames(&mut self) -> u64 {
        self.command("-stack-list-frames")
    }
    pub fn select_frame(&mut self, level: usize) -> u64 {
        self.command(&format!("-stack-select-frame {level}"))
    }
    pub fn variables(&mut self) -> u64 {
        self.command("-stack-list-variables --all-values")
    }
    pub fn evaluate(&mut self, expression: &str) -> u64 {
        self.command(&format!(
            "-data-evaluate-expression \"{}\"",
            mi_escape(expression)
        ))
    }
    pub fn insert_breakpoint(&mut self, file: &str, line: usize) -> u64 {
        self.insert_breakpoint_with_condition(file, line, None)
    }
    pub fn insert_breakpoint_with_condition(
        &mut self,
        file: &str,
        line: usize,
        condition: Option<&str>,
    ) -> u64 {
        let location = format!("\"{}:{}\"", mi_escape(file), line);
        if let Some(condition) = condition.filter(|condition| !condition.trim().is_empty()) {
            self.command(&format!(
                "-break-insert -c \"{}\" {}",
                mi_escape(condition),
                location
            ))
        } else {
            self.command(&format!("-break-insert {}", location))
        }
    }
    pub fn insert_function_breakpoint(&mut self, function: &str) -> u64 {
        self.command(&format!("-break-insert \"{}\"", mi_escape(function)))
    }
    pub fn clear_breakpoint(&mut self, file: &str, line: usize) -> u64 {
        self.command(&format!(
            "-interpreter-exec console \"clear {}:{}\"",
            mi_escape(file),
            line
        ))
    }
    pub fn clear_function_breakpoint(&mut self, function: &str) -> u64 {
        self.command(&format!(
            "-interpreter-exec console \"clear {}\"",
            mi_escape(function)
        ))
    }
    pub fn exit(&mut self) -> u64 {
        self.command("-gdb-exit")
    }

    pub fn try_recv(&self) -> Option<String> {
        self.rx.try_recv().ok()
    }
    pub fn is_running(&mut self) -> bool {
        self.child.try_wait().ok().flatten().is_none()
    }
}

impl Drop for GdbMiClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn token_and_class(line: &str) -> (Option<u64>, &str) {
    let digits = line.chars().take_while(|ch| ch.is_ascii_digit()).count();
    if digits == 0 {
        return (None, line);
    }
    let token = line[..digits].parse().ok();
    (token, &line[digits..])
}

pub fn mi_string(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('\'') => out.push('\''),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

pub fn mi_key<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{key}=\"");
    let start = text.find(&needle)? + needle.len();
    let rest = &text[start..];
    let mut escaped = false;
    for (index, ch) in rest.char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(&rest[..index]);
        }
    }
    None
}

fn object_end(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for index in open..bytes.len() {
        let ch = bytes[index] as char;
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
        } else if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

fn objects_after(text: &str, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while let Some(found) = text[offset..].find(key) {
        let key_at = offset + found;
        let Some(open_relative) = text[key_at..].find('{') else {
            break;
        };
        let open = key_at + open_relative;
        let Some(close) = object_end(text, open) else {
            break;
        };
        out.push(text[open..=close].to_string());
        offset = close + 1;
    }
    out
}

pub fn parse_frames(result: &str) -> Vec<(usize, String, Option<String>, usize)> {
    objects_after(result, "frame=")
        .into_iter()
        .map(|frame| {
            let level = mi_key(&frame, "level")
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
            let function = mi_key(&frame, "func")
                .map(mi_string)
                .unwrap_or_else(|| "unknown".into());
            let file = mi_key(&frame, "fullname")
                .or_else(|| mi_key(&frame, "file"))
                .map(mi_string);
            let line = mi_key(&frame, "line")
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
            (level, function, file, line)
        })
        .collect()
}

pub fn parse_variables(result: &str) -> Vec<(String, String)> {
    let Some(start) = result.find("variables=[") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut offset = start + "variables=[".len();
    while let Some(open_relative) = result[offset..].find('{') {
        let open = offset + open_relative;
        let before = &result[offset..open];
        if before.contains(']') {
            break;
        }
        let Some(close) = object_end(result, open) else {
            break;
        };
        let object = &result[open..=close];
        if let Some(name) = mi_key(object, "name").map(mi_string) {
            let value = mi_key(object, "value").map(mi_string).unwrap_or_default();
            out.push((name, value));
        }
        offset = close + 1;
    }
    out
}

pub fn console_text(line: &str) -> Option<String> {
    let first = line.chars().next()?;
    if !matches!(first, '~' | '&' | '@') {
        return None;
    }
    let text = &line[1..];
    if !text.starts_with('"') {
        return None;
    }
    mi_key(&format!("x={text}"), "x").map(mi_string)
}

fn mi_escape(file: &str) -> String {
    file.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

pub fn stopped_location(line: &str) -> Option<(Option<String>, usize, String, String)> {
    if !line.starts_with("*stopped,") {
        return None;
    }
    let reason = mi_key(line, "reason").map(mi_string).unwrap_or_default();
    let file = mi_key(line, "fullname")
        .or_else(|| mi_key(line, "file"))
        .map(mi_string);
    let line_number = mi_key(line, "line")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let function = mi_key(line, "func").map(mi_string).unwrap_or_default();
    Some((file, line_number, function, reason))
}

pub fn result_value(result: &str, key: &str) -> Option<String> {
    mi_key(result, key).map(mi_string)
}

pub fn json_debug_state(
    frames: &[(usize, String, Option<String>, usize)],
    variables: &[(String, String)],
) -> Value {
    serde_json::json!({
        "frames": frames.iter().map(|(level, function, file, line)| serde_json::json!({"level": level, "function": function, "file": file, "line": line})).collect::<Vec<_>>(),
        "variables": variables.iter().map(|(name, value)| serde_json::json!({"name": name, "value": value})).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_stopped_location() {
        let line = r#"*stopped,reason="breakpoint-hit",thread-id="1",frame={addr="0x1",func="main",file="src/main.rs",fullname="/tmp/ws/src/main.rs",line="7"},stopped-threads="all""#;
        let (file, line_number, function, reason) = stopped_location(line).unwrap();
        assert_eq!(file.as_deref(), Some("/tmp/ws/src/main.rs"));
        assert_eq!(line_number, 7);
        assert_eq!(function, "main");
        assert_eq!(reason, "breakpoint-hit");
    }

    #[test]
    fn parses_frames_and_variables() {
        let frames = r#"3^done,stack=[frame={level="0",func="main",file="main.rs",fullname="/tmp/main.rs",line="4"},frame={level="1",func="start",line="0"}]"#;
        assert_eq!(
            parse_frames(frames)[0],
            (0, "main".into(), Some("/tmp/main.rs".into()), 4)
        );
        let variables =
            r#"4^done,variables=[{name="argc",value="1"},{name="name",value="\"world\""}]"#;
        assert_eq!(
            parse_variables(variables),
            vec![
                ("argc".into(), "1".into()),
                ("name".into(), "\"world\"".into())
            ]
        );
    }

    #[test]
    fn parses_console_text() {
        assert_eq!(console_text(r#"~"hello\n""#).as_deref(), Some("hello\n"));
    }
    #[test]
    fn values_with_brackets_and_newlines_stay_in_a_single_mi_record() {
        let line = r#"3^done,variables=[{name="a",value="a[0] = 4"},{name="b",value="23"}]"#;
        assert_eq!(parse_variables(line).len(), 2);
        let text = "a\nb\r\"x\"\\";
        let escaped = mi_escape(text);
        assert!(!escaped.contains(['\n', '\r']));
        assert_eq!(mi_string(&escaped), text);
        assert!(stopped_location("user code printed *stopped,reason=").is_none());
    }
    #[test]
    fn gdb_mi_client_stops_at_breakpoint() {
        if crate::quiet_command("gdb")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        if crate::quiet_command("rustc")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let root = std::env::temp_dir().join(format!("rust-code-gdb-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("main.rs");
        let binary = root.join("fixture");
        std::fs::write(
            &source,
            "fn main() {\n    let value = 40;\n    println!(\"value {}\", value + 2);\n}\n",
        )
        .unwrap();
        let output = crate::quiet_command("rustc")
            .arg("-g")
            .arg(&source)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        if !output.status.success() {
            return;
        }
        let breakpoint = (source.to_string_lossy().to_string(), 3, String::new());
        let mut client = GdbMiClient::spawn(&binary, &[], &root, &[breakpoint], &[], false)
            .expect("gdb client should start");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        let mut stopped = None;
        while std::time::Instant::now() < deadline && stopped.is_none() {
            match client
                .rx
                .recv_timeout(std::time::Duration::from_millis(200))
            {
                Ok(line) => {
                    if let Some(location) = stopped_location(&line) {
                        stopped = Some(location);
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        assert!(
            stopped.is_some(),
            "expected gdb to report a stopped location"
        );
    }
}
