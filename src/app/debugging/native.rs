use super::*;
impl VSCodeClone {
    pub(in crate::app) fn poll_debug(&mut self) {
        self.poll_build();
        let mut lines = Vec::new();
        let mut exited = false;
        if let Some(client) = &mut self.debug_client {
            while let Some(line) = client.try_recv() {
                lines.push(line);
                if lines.len() >= 160 {
                    break;
                }
            }
            exited = !client.is_running();
        }
        for line in lines {
            if let Some(text) = debug::console_text(&line) {
                for output_line in text.lines().take(8) {
                    let output_line = output_line.trim_end();
                    if !output_line.is_empty()
                        && !output_line.starts_with("GNU gdb")
                        && !output_line.starts_with("Reading symbols")
                    {
                        self.panel.console.push(output_line.to_string());
                    }
                }
            }
            let (token, record) = debug::token_and_class(&line);
            if !line.is_empty()
                && !line.starts_with(['~', '@', '&', '*', '=', '+', '^'])
                && !line.starts_with("(gdb)")
                && !(token.is_some() && record.starts_with('^'))
            {
                self.panel.console.push(line.clone());
            }
            if let Some((file, line_number, function, reason)) = debug::stopped_location(&line) {
                if reason.starts_with("exited") {
                    self.panel.console.push("Debuggee exited.".into());
                    self.stop_debugging();
                    continue;
                }
                self.clear_pause();
                self.debug_stopped = true;
                self.debugger.protocol.paused = if reason.contains("breakpoint") {
                    "Paused On Breakpoint".into()
                } else {
                    "Paused On Step".into()
                };
                self.debug_function = function;
                if let Some(file) = file {
                    let path = PathBuf::from(file);
                    self.debug_location = Some((path.clone(), line_number));
                    if line_number > 0 {
                        self.reveal_debug_location(path, line_number, 1);
                    }
                }
                if let Some(client) = &mut self.debug_client {
                    self.debug_stack_request = Some(client.stack_frames());
                    self.debug_variables_request = Some(client.variables());
                    for expression in self.watch_expressions.clone() {
                        let token = client.evaluate(&expression);
                        self.debug_watch_requests.insert(token, expression);
                    }
                }
            }
            if let Some(token) = token {
                if record.starts_with("^error")
                    && !self.debug_watch_requests.contains_key(&token)
                    && !self.debug_hover_requests.contains_key(&token)
                    && !self.debug_eval_requests.contains_key(&token)
                    && let Some(message) = debug::result_value(record, "msg")
                {
                    self.panel.console.push(message);
                }
                if Some(token) == self.debug_stack_request && record.starts_with("^done") {
                    self.debug_frames = debug::parse_frames(record)
                        .into_iter()
                        .map(|(level, function, file, line)| {
                            (level, function, file.map(PathBuf::from), line)
                        })
                        .collect();
                    self.debug_stack_request = None;
                }
                if Some(token) == self.debug_variables_request && record.starts_with("^done") {
                    self.debug_variables = debug::parse_variables(record);
                    self.debug_variables_request = None;
                }
                if let Some(expression) = self.debug_watch_requests.get(&token).cloned() {
                    if record.starts_with("^done") {
                        let value = debug::result_value(record, "value")
                            .unwrap_or_else(|| "<no value>".into());
                        self.watch_values.insert(expression, value);
                    } else if record.starts_with("^error") {
                        let message = debug::result_value(record, "msg")
                            .unwrap_or_else(|| "evaluation failed".into());
                        self.watch_values
                            .insert(expression, format!("error: {message}"));
                    }
                    self.debug_watch_requests.remove(&token);
                }
                if let Some(expression) = self.debug_hover_requests.get(&token).cloned() {
                    if record.starts_with("^done") {
                        let value = debug::result_value(record, "value")
                            .unwrap_or_else(|| "<no value>".into());
                        self.debug_hover_values.insert(expression, value);
                    } else if record.starts_with("^error") {
                        let message = debug::result_value(record, "msg")
                            .unwrap_or_else(|| "evaluation failed".into());
                        self.debug_hover_values
                            .insert(expression, format!("error: {message}"));
                    }
                    self.debug_hover_requests.remove(&token);
                }
                if let Some(expression) = self.debug_eval_requests.get(&token).cloned() {
                    if record.starts_with("^done") {
                        let value = debug::result_value(record, "value")
                            .unwrap_or_else(|| "<no value>".into());
                        self.panel.console.push(value);
                    } else if record.starts_with("^error") {
                        let message = debug::result_value(record, "msg")
                            .unwrap_or_else(|| "evaluation failed".into());
                        self.panel.console.push(format!("{expression}: {message}"));
                    }
                    self.debug_eval_requests.remove(&token);
                }
            }
        }
        if exited && self.debug_client.is_some() {
            self.panel.console.push("Debugger exited.".into());
            self.stop_debugging();
        }
    }
}
