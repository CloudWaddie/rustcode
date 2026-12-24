use super::*;

#[derive(Default)]
struct View {
    scroll: f32,
    horizontal: f32,
    selected: Option<(usize, usize)>,
    last_lines: usize,
    tracking: bool,
}
#[derive(Default)]
pub(super) struct Logs {
    channel: String,
    partial: HashSet<String>,
    pub locked: bool,
    pub wrap: bool,
    views: [View; 2],
    history: Vec<String>,
    recent: Option<usize>,
}
impl Logs {
    pub(super) fn channel(&self) -> &str {
        if self.channel.is_empty() {
            "Tasks"
        } else {
            &self.channel
        }
    }
    pub(super) fn set_channel(&mut self, value: String) {
        self.channel = value;
        self.reset(1);
    }
    pub(super) fn reset(&mut self, tab: usize) {
        self.views[tab - 1] = View::default();
    }
}
fn channel_of(line: &str) -> (&str, &str) {
    if let Some((group, text)) = line.strip_prefix('[').and_then(|s| s.split_once("] ")) {
        return (group, text);
    }
    ("Window", line)
}
fn accepts(channel: &str, line: &str) -> bool {
    channel == "All" || channel_of(line).0 == channel
}
fn filter_log<'a>(log: &'a [String], channel: Option<&str>, text: &str) -> Vec<&'a str> {
    let input = text.trim();
    let exclude = input.starts_with('!');
    let needle = input
        .strip_prefix(['!', '\\'])
        .unwrap_or(input)
        .to_lowercase();
    log.iter()
        .filter_map(|line| {
            let Some(channel) = channel else {
                return Some(line.as_str());
            };
            if !accepts(channel, line) {
                return None;
            }
            Some(if channel == "All" {
                line.as_str()
            } else {
                channel_of(line).1
            })
        })
        .flat_map(|line| line.split('\n'))
        .filter(|line| needle.is_empty() || line.to_lowercase().contains(&needle) != exclude)
        .collect()
}
impl VSCodeClone {
    pub(in crate::app) fn show_all_output(&mut self) {
        self.panel.logs.set_channel("All".into());
    }
    pub(super) fn output_channels(&self) -> Vec<String> {
        let mut entries = vec!["Tasks".into(), "Window".into(), "All".into()];
        for line in &self.output_log {
            let name = channel_of(line).0;
            if !entries.iter().any(|item| item == name) {
                entries.push(name.to_owned());
            }
        }
        if !entries.iter().any(|name| name == self.panel.logs.channel()) {
            entries.push(self.panel.logs.channel().into());
        }
        entries.sort_by_cached_key(|s| s.to_lowercase());
        entries
    }
    pub(super) fn clear_log(&mut self) {
        let channel = self.panel.logs.channel().to_string();
        if channel == "All" {
            self.panel.logs.partial.clear();
        } else {
            self.panel.logs.partial.remove(&channel);
        }
        self.output_log.retain(|entry| !accepts(&channel, entry));
        self.panel.logs.reset(1);
    }
    pub(super) fn copy_log(&self, ctx: &egui::Context) {
        ctx.copy_text(
            filter_log(
                &self.output_log,
                Some(self.panel.logs.channel()),
                &self.panel.filters[1],
            )
            .join("\n"),
        );
    }

    fn draw_repl(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        p.line_segment(
            [r.left_top(), r.right_top()],
            Stroke::new(1., INPUT_BORDER()),
        );
        p.text(
            r.left_center() + Vec2::X * 16.,
            Align2::CENTER_CENTER,
            icons::CHEVRON_RIGHT.to_string(),
            font(16.),
            FG(),
        );
        let id = field_id(5);
        let focused = ui.memory(|m| m.has_focus(id));
        let mut request = self.panel.request == Some(Target::Console);
        let mut submit = false;
        if focused {
            let logs = &mut self.panel.logs;
            if !logs.history.is_empty() {
                let direction = ui.input_mut(|input| {
                    if controls::take_plain_key(input, Key::ArrowUp) {
                        -1
                    } else if controls::take_plain_key(input, Key::ArrowDown) {
                        1
                    } else {
                        0
                    }
                });
                let end = logs.history.len();
                if direction != 0 {
                    let i = logs
                        .recent
                        .unwrap_or(end)
                        .saturating_add_signed(direction)
                        .min(end);
                    self.debug_console_input = logs.history.get(i).cloned().unwrap_or_default();
                    logs.recent = Some(i);
                    request = true;
                }
            }
            submit = ui.input_mut(|i| controls::take_plain_key(i, Key::Enter));
        }
        if request || submit {
            ui.memory_mut(|m| m.request_focus(id));
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(self.debug_console_input.chars().count()),
                )));
            state.store(ui.ctx(), id);
        }
        let bounds = Rect::from_min_max(r.min + Vec2::new(30., 2.), r.max - Vec2::new(2., 3.));
        if bounds.is_positive() {
            let hint = if self.debug_client.is_none() && self.dap_client.is_none() {
                "Please start a debug session to evaluate expressions"
            } else {
                ""
            };
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(bounds)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.set_clip_rect(bounds);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.debug_console_input)
                            .id(id)
                            .frame(Frame::NONE)
                            .lock_focus(true)
                            .font(mono(14.))
                            .text_color(FG())
                            .desired_width(bounds.width())
                            .margin(Margin::ZERO)
                            .hint_text(
                                egui::RichText::new(hint)
                                    .font(mono(14.))
                                    .color(FG_DISABLED()),
                            ),
                    );
                },
            );
        }
        if submit && !self.debug_console_input.trim().is_empty() {
            let expression = std::mem::take(&mut self.debug_console_input)
                .trim()
                .to_string();
            let logs = &mut self.panel.logs;
            if logs.history.last() != Some(&expression) {
                logs.history.push(expression.clone());
                if logs.history.len() > 100 {
                    logs.history.remove(0);
                }
            }
            logs.recent = None;
            self.panel.console.push(format!("> {expression}"));
            if let Some(client) = &mut self.debug_client {
                let token = client.evaluate(&expression);
                self.debug_eval_requests.insert(token, expression);
            } else if let Some(client) = &mut self.dap_client {
                let seq = client.evaluate(&expression, self.dap_frame_id, "repl");
                self.debug_eval_requests.insert(seq, expression);
            } else {
                self.panel.console.push("No active debug session.".into());
            }
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn draw_logs(&mut self, ui: &mut Ui, mut body: Rect) {
        let tab = self.bottom_tab;
        let debug = tab == 2;
        if debug {
            let repl = Rect::from_min_max(Pos2::new(body.left(), body.bottom() - 25.), body.max);
            self.draw_repl(ui, repl);
            body.max.y = repl.top();
        }
        if body.height() < 10. {
            return;
        }
        let logs = &mut self.panel.logs;
        let lines = if debug {
            self.panel.console.filtered(&self.panel.filters[2])
        } else {
            filter_log(
                &self.output_log,
                Some(logs.channel()),
                &self.panel.filters[1],
            )
            .into_iter()
            .map(|s| (s, None))
            .collect()
        };
        let mut wrapped = Vec::new();
        let width = ((body.width() - if debug { 46. } else { 32. })
            / ui.fonts_mut(|fonts| fonts.glyph_width(&mono(14.), 'm')))
        .max(2.) as usize;
        let lines = if debug || logs.wrap {
            for (mut text, level) in lines {
                while let Some((i, _)) = text.char_indices().nth(width) {
                    wrapped.push((&text[..i], level));
                    text = &text[i..];
                }
                wrapped.push((text, level));
            }
            wrapped
        } else {
            lines
        };
        let state = &mut logs.views[tab - 1];
        let p = ui.painter().with_clip_rect(body);
        let row_h = 19.;
        let height = lines.len() as f32 * row_h;
        let max = (height - body.height()).max(0.);
        if !logs.locked
            && (state.tracking || state.last_lines == 0)
            && lines.len() != state.last_lines
        {
            state.scroll = max;
        }
        state.last_lines = lines.len();
        if ui.rect_contains_pointer(body) {
            let delta = ui.input(|i| i.smooth_scroll_delta);
            state.scroll -= delta.y;
            if delta.x != 0. {
                let limit = (lines
                    .iter()
                    .map(|(s, _)| s.chars().count())
                    .max()
                    .unwrap_or(0)
                    .saturating_sub(width)) as f32
                    * 8.5;
                state.horizontal = (state.horizontal - delta.x).clamp(0., limit);
            }
        }
        if debug || logs.wrap {
            state.horizontal = 0.;
        }
        if let Some(key) = self.panel.key {
            match key {
                Key::ArrowDown => state.scroll += row_h,
                Key::ArrowUp => state.scroll -= row_h,
                Key::Home => state.scroll = 0.,
                Key::End => state.scroll = max,
                Key::PageDown => state.scroll += body.height(),
                Key::PageUp => state.scroll -= body.height(),
                Key::A if !lines.is_empty() => state.selected = Some((0, lines.len() - 1)),
                _ => {}
            }
        }
        state.scroll = state.scroll.clamp(0., max);
        let response = ui.interact(
            body,
            ui.scope_id().with("select-log"),
            Sense::click_and_drag(),
        );
        let at = |pos: Pos2| {
            (((pos.y - body.top() + state.scroll) / row_h).floor() as usize)
                .min(lines.len().saturating_sub(1))
        };
        if !lines.is_empty()
            && let Some(pos) = response.interact_pointer_pos()
        {
            if response.clicked() {
                state.selected = Some((at(pos), at(pos)));
            }
            if response.dragged() {
                let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
                state.selected = Some((at(origin), at(pos)));
            }
        }
        let selection = state.selected.map(|(a, b)| a.min(b)..=a.max(b));
        if self.panel.focused
            && !ui.memory(|m| m.has_focus(field_id(5)) || m.has_focus(field_id(tab)))
            && (self.panel.key == Some(Key::C)
                || ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))))
            && let Some(copy) = selection.clone().and_then(|range| lines.get(range))
        {
            ui.ctx()
                .copy_text(copy.iter().map(|(s, _)| *s).collect::<Vec<_>>().join("\n"));
        }
        let first = (state.scroll / row_h) as usize;
        for (index, (line, level)) in lines
            .iter()
            .enumerate()
            .skip(first)
            .take((body.height() / row_h).ceil() as usize + 1)
        {
            let r = Rect::from_min_size(
                body.min + Vec2::Y * (index as f32 * row_h - state.scroll),
                Vec2::new(body.width(), row_h),
            );
            if selection.as_ref().is_some_and(|sel| sel.contains(&index)) {
                p.rect_filled(r, 0, ACTIVE());
            }
            let lower = line.to_ascii_lowercase();
            let color = if let Some(level) = level {
                level.color()
            } else if lower.contains("error")
                || lower.contains("failed")
                || lower.starts_with("no active debug")
            {
                Color32::from_rgb(244, 135, 113)
            } else if lower.contains("warn") {
                Color32::from_rgb(204, 167, 0)
            } else {
                FG()
            };
            p.text(
                r.left_center() + Vec2::new(if debug { 34. } else { 20. } - state.horizontal, -1.),
                Align2::LEFT_CENTER,
                *line,
                mono(14.),
                color,
            );
        }
        if lines.is_empty()
            && !debug
            && self.panel.focused
            && !ui.memory(|m| m.has_focus(field_id(1)))
        {
            p.rect_filled(
                Rect::from_min_size(body.min + Vec2::X * 20., Vec2::new(2., row_h)),
                0,
                FG(),
            );
        }
        controls::scrollbar(
            ui,
            ui.scope_id().with("log-scroll"),
            body,
            height,
            &mut state.scroll,
        );
        state.tracking = state.scroll >= max - 1.;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn channels_use_the_producer_and_filter_each_line() {
        let log = vec![
            "[Tasks] ready\nBuilding".into(),
            "[Test] running tasks".into(),
            "Git task".into(),
        ];
        assert_eq!(filter_log(&log, Some("Tasks"), "!READY"), ["Building"]);
        assert_eq!(filter_log(&log, Some("Test"), "running"), ["running tasks"]);
        assert_eq!(filter_log(&log, Some("Window"), ""), ["Git task"]);
        assert_eq!(filter_log(&log, None, "task").len(), 3);
    }
}
fn append(log: &mut Vec<String>, partial: &mut HashSet<String>, name: &str, text: &str) {
    for chunk in text.split_inclusive('\n') {
        let part = chunk
            .strip_suffix('\n')
            .unwrap_or(chunk)
            .trim_end_matches('\r');
        if partial.remove(name)
            && let Some(previous) = log.iter_mut().rev().find(|item| channel_of(item).0 == name)
        {
            previous.push_str(part);
        } else {
            log.push(format!("[{name}] {part}"));
        }
        if !chunk.ends_with('\n') {
            partial.insert(name.to_owned());
        }
    }
}

impl VSCodeClone {
    pub(in crate::app) fn output_event(&mut self, ctx: &egui::Context, event: &serde_json::Value) {
        let name = event["channel"]
            .as_str()
            .unwrap_or("Extension")
            .replace([']', '\n', '\r'], " ");
        let name = if name.trim().is_empty() || matches!(name.as_str(), "All" | "Window" | "Tasks")
        {
            format!("{name} (Extension)")
        } else {
            name
        };
        let op = event["operation"].as_str().unwrap_or("append");
        if matches!(op, "clear" | "replace" | "dispose") {
            self.output_log.retain(|line| channel_of(line).0 != name);
            self.panel.logs.partial.remove(&name);
            if self.panel.logs.channel() == name {
                self.panel.logs.reset(1);
            }
        }
        match op {
            "append" | "replace" => append(
                &mut self.output_log,
                &mut self.panel.logs.partial,
                &name,
                event["text"].as_str().unwrap_or_default(),
            ),
            "show" => {
                if event["preserveFocus"] == true {
                    self.panel_visible = true;
                    self.bottom_tab = 1;
                    self.terminal_focused = false;
                } else {
                    self.focus_panel(ctx, 1);
                }
                self.panel.logs.set_channel(name);
            }
            "hide" | "dispose" if self.bottom_tab == 1 && self.panel.logs.channel() == name => {
                if self.panel.focused {
                    self.leave_panel(ctx, true);
                } else {
                    self.panel_visible = false;
                }
                if op == "dispose" {
                    self.panel.logs.set_channel("Tasks".into());
                }
            }
            _ => {}
        }
    }
}

#[test]
fn incomplete_output_lines_stay_in_their_own_channel() {
    let mut log = vec![];
    let mut partial = HashSet::new();
    append(&mut log, &mut partial, "one", "hello ");
    append(&mut log, &mut partial, "two", "other");
    append(&mut log, &mut partial, "one", "world\r\nnew");
    append(&mut log, &mut partial, "two", " channel\n");
    assert_eq!(filter_log(&log, Some("one"), ""), ["hello world", "new"]);
    assert_eq!(filter_log(&log, Some("two"), ""), ["other channel"]);
}
