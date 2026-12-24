use super::*;
use controls::text_width;

pub(super) enum Row {
    Scope(Variable),
    Item(Variable, u64, usize, Option<usize>),
    Thread(u64, String),
    Frame(usize, String, Option<PathBuf>, usize),
    File(PathBuf),
    Point(PathBuf, usize),
    Function(usize, String),
    Exception(usize, String, bool),
    Edit,
}
fn name(file: &Path) -> String {
    file.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn arrow(p: &egui::Painter, x: f32, y: f32, open: bool) {
    p.text(
        Pos2::new(x, y),
        Align2::CENTER_CENTER,
        if open {
            icons::CHEVRON_DOWN
        } else {
            icons::CHEVRON_RIGHT
        }
        .to_string(),
        font(14.),
        FG_DIM(),
    );
}
fn check(p: &egui::Painter, center: Pos2, on: bool) {
    let r = Rect::from_center_size(center, Vec2::splat(18.));
    p.rect_filled(r, 3, PANEL_ALT());
    p.rect_stroke(
        r,
        3,
        Stroke::new(1., mix(FG(), BG(), 0.48)),
        StrokeKind::Inside,
    );
    if on {
        p.text(
            center,
            Align2::CENTER_CENTER,
            icons::CHECK.to_string(),
            font(16.),
            FG_DIM(),
        );
    }
}
fn badge(p: &egui::Painter, right: Pos2, text: &str, bg: Color32, fg: Color32, round: u8) -> f32 {
    let w = (text_width(p, text, font(11.)) + 10.).max(18.);
    let area = Rect::from_center_size(right - Vec2::new(w * 0.5, 0.), Vec2::new(w, 18.));
    p.rect_filled(area, round, bg);
    p.text(area.center(), Align2::CENTER_CENTER, text, font(11.), fg);
    area.left()
}
fn value_color(var: &Variable) -> Color32 {
    if var.kind == "string" || var.kind == "str" || var.value.starts_with(['"', '\'']) {
        Color32::from_rgb(0xce, 0x91, 0x78)
    } else if matches!(
        var.kind.as_str(),
        "integer" | "int" | "number" | "float" | "double"
    ) || var.value.parse::<f64>().is_ok()
    {
        Color32::from_rgb(0xb5, 0xce, 0xa8)
    } else if matches!(var.value.as_str(), "true" | "false" | "True" | "False") {
        Color32::from_rgb(0x56, 0x9c, 0xd6)
    } else {
        FG_DIM()
    }
}
fn text_rect(hit: Rect, x: f32, end: f32) -> Rect {
    Rect::from_min_max(Pos2::new(x, hit.top()), Pos2::new(end, hit.bottom()))
}
impl VSCodeClone {
    fn debug_children(&self, items: &mut Vec<Row>, parent: u64, depth: usize) {
        let p = &self.debugger.protocol;
        if depth > 32 || !p.expanded.contains(&parent) {
            return;
        }
        if let Some(children) = p.children.get(&parent) {
            for v in children {
                if items.len() >= 10000 {
                    break;
                }
                if self
                    .debugger
                    .view
                    .variable_edit
                    .as_ref()
                    .is_some_and(|(id, name, _)| *id == parent && name == &v.name)
                {
                    items.push(Row::Edit);
                } else {
                    items.push(Row::Item(v.clone(), parent, depth, None));
                    if v.reference > 0 {
                        self.debug_children(items, v.reference, depth + 1);
                    }
                }
            }
        }
    }
    pub(super) fn debug_sections(&self, open: [bool; 5]) -> [Vec<Row>; 5] {
        let mut items: [Vec<Row>; 5] = Default::default();
        let p = &self.debugger.protocol;
        if open[0] {
            for scope in &p.scopes {
                items[0].push(Row::Scope(scope.clone()));
                self.debug_children(&mut items[0], scope.reference, 1);
            }
            if self.debug_client.is_some() && self.debug_stopped {
                items[0].push(Row::Scope(Variable {
                    name: "Locals".into(),
                    ..Default::default()
                }));
                if !self.debugger.view.native_collapsed {
                    for (name, value) in &self.debug_variables {
                        items[0].push(Row::Item(
                            Variable {
                                name: name.clone(),
                                value: value.clone(),
                                expression: Some(name.clone()),
                                ..Default::default()
                            },
                            0,
                            1,
                            None,
                        ));
                    }
                }
            }
        }
        if open[1] {
            for (i, expression) in self.watch_expressions.iter().enumerate() {
                if self.debugger.view.watch_edit == Some(i) {
                    items[1].push(Row::Edit);
                    continue;
                }
                let mut var =
                    p.watches
                        .get(expression)
                        .cloned()
                        .unwrap_or_else(|| Variable {
                            value: self.watch_values.get(expression).cloned().unwrap_or_else(
                                || {
                                    if self.debug_stopped {
                                        "…".into()
                                    } else {
                                        "not available".into()
                                    }
                                },
                            ),
                            ..Default::default()
                        });
                var.name = expression.clone();
                var.expression = Some(expression.clone());
                let reference = var.reference;
                items[1].push(Row::Item(var, 0, 0, Some(i)));
                if reference > 0 {
                    self.debug_children(&mut items[1], reference, 1);
                }
            }
            if self.watch_input_open && self.debugger.view.watch_edit.is_none() {
                items[1].push(Row::Edit);
            }
        }
        if open[2] && self.debug_active {
            let mut session = self
                .debugger
                .session
                .as_ref()
                .map(|s| name(Path::new(&s.program)))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Main Thread".into());
            if let Some((process, pid)) = &p.process
                && *pid > 0
            {
                session = format!(
                    "{} [{pid}] « {}",
                    if process.is_empty() {
                        &session
                    } else {
                        process
                    },
                    self.debugger
                        .session
                        .as_ref()
                        .map(|c| c.name.as_str())
                        .unwrap_or("Launch")
                );
            }
            let threads = if p.threads.len() > 1 {
                p.threads.clone()
            } else {
                vec![(self.dap_thread_id.unwrap_or(0), session)]
            };
            for (id, title) in threads {
                if !self.simple_call_stack() {
                    items[2].push(Row::Thread(id, title));
                }
                if self.dap_thread_id.unwrap_or(0) == id
                    && (self.simple_call_stack()
                        || !self.debugger.view.collapsed_threads.contains(&id))
                {
                    items[2].extend(self.debug_frames.iter().map(|(id, func, file, line)| {
                        Row::Frame(*id, func.clone(), file.clone(), *line)
                    }));
                }
            }
        }
        if open[3] {
            items[3].extend(p.sources.iter().cloned().map(Row::File));
        }
        if open[4] {
            items[4].extend(
                p.exceptions
                    .iter()
                    .enumerate()
                    .map(|(i, (_, label, on))| Row::Exception(i, label.clone(), *on)),
            );
            items[4].extend(
                self.function_breakpoints
                    .iter()
                    .enumerate()
                    .map(|(i, name)| Row::Function(i, name.clone())),
            );
            if self.function_breakpoint_input_open {
                items[4].push(Row::Edit);
            }
            let mut points = self
                .breakpoints
                .iter()
                .flat_map(|(file, lines)| lines.iter().map(move |&line| (file, line)))
                .collect::<Vec<_>>();
            points.sort_unstable();
            items[4].extend(
                points
                    .into_iter()
                    .map(|(file, line)| Row::Point(file.clone(), line)),
            );
        }
        items
    }
    fn toggle_reference(&mut self, reference: u64) {
        if reference == 0 {
            self.debugger.view.native_collapsed = !self.debugger.view.native_collapsed;
            return;
        }
        let p = &mut self.debugger.protocol;
        if p.expanded.remove(&reference) {
            return;
        }
        p.expanded.insert(reference);
        if !p.children.contains_key(&reference) {
            self.inspect_variables(reference);
        }
    }

    pub(super) fn debug_row(
        &mut self,
        ui: &mut Ui,
        hit: Rect,
        section: usize,
        index: usize,
        row: Row,
    ) {
        if matches!(row, Row::Edit) {
            self.debug_input(ui, hit);
            return;
        }
        let p = ui.painter().clone();
        let response = ui.interact(
            hit,
            ui.scope_id().with(("debug", section, index)),
            Sense::click(),
        );
        let hovered = response.hovered();
        let clicked = response.clicked();
        let x = hit.left();
        let right = hit.right();
        let y = hit.center().y;
        let at = response.interact_pointer_pos().unwrap_or(hit.center());
        let simple = self.simple_call_stack();
        let current = !simple
            && match &row {
                Row::Frame(id, ..) => *id == self.debugger.selected,
                Row::Point(file, line) => self
                    .debug_location
                    .as_ref()
                    .is_some_and(|(p, l)| p == file && l == line),
                _ => false,
            };
        if hovered || current {
            p.rect_filled(
                hit,
                4,
                if current {
                    mix(BG(), FG(), 0.1)
                } else {
                    HOVER()
                },
            );
        }
        let fg = if current { FG_BRIGHT() } else { FG() };
        match row {
            Row::Scope(scope) => {
                let expanded = if scope.reference > 0 {
                    self.debugger.protocol.expanded.contains(&scope.reference)
                } else {
                    !self.debugger.view.native_collapsed
                };
                arrow(&p, x + 19., y, expanded);
                label(
                    &p,
                    text_rect(hit, x + 30., right - 8.),
                    &scope.name,
                    bold(11.),
                    fg,
                );
                if clicked {
                    self.toggle_reference(scope.reference);
                }
            }
            Row::Item(var, parent, depth, watch) => {
                let left = x + 30. + depth as f32 * 8.;
                let end = right - if watch.is_some() && hovered { 25. } else { 4. };
                if var.reference > 0 {
                    arrow(
                        &p,
                        left - 11.,
                        y,
                        self.debugger.protocol.expanded.contains(&var.reference),
                    );
                }
                let key = if var.value.is_empty() && var.kind.is_empty() {
                    var.name.clone()
                } else {
                    format!("{} = ", var.name)
                };
                let width = text_width(&p, &key, mono(13.));
                label(
                    &p,
                    text_rect(hit, left, end),
                    &key,
                    mono(13.),
                    Color32::from_rgb(0xc5, 0x86, 0xc0),
                );
                label(
                    &p,
                    text_rect(hit, left + width, end),
                    &var.value,
                    mono(13.),
                    value_color(&var),
                );
                if hovered {
                    response
                        .clone()
                        .on_hover_text(format!("{} = {}", var.name, var.value));
                }
                if let Some(i) = watch {
                    if hovered {
                        p.text(
                            Pos2::new(right - 14., y),
                            Align2::CENTER_CENTER,
                            icons::CLOSE.to_string(),
                            font(16.),
                            fg,
                        );
                    }
                    if clicked && at.x > right - 25. {
                        self.remove_watch(i);
                        return;
                    }
                    if response.secondary_clicked() {
                        self.debug_popup(ui.ctx(), at, Menu::Watch(i));
                    } else if response.double_clicked() {
                        self.edit_watch(Some(i));
                    }
                } else if response.secondary_clicked() {
                    self.debug_popup(ui.ctx(), at, Menu::Variable(var.clone(), parent));
                } else if response.double_clicked() {
                    self.edit_variable(parent, &var);
                }
                if clicked && var.reference > 0 && !response.double_clicked() {
                    self.toggle_reference(var.reference);
                }
            }
            Row::Thread(id, title) => {
                let selected = self.dap_thread_id.unwrap_or(0) == id;
                let open = selected && !self.debugger.view.collapsed_threads.contains(&id);
                arrow(&p, x + 19., y, open);
                p.text(
                    Pos2::new(x + 38., y),
                    Align2::CENTER_CENTER,
                    "\u{eaaf}",
                    font(16.),
                    FG_DIM(),
                );
                let reason = if self.debugger.build.is_some() {
                    "Building"
                } else if selected && self.debug_stopped {
                    &self.debugger.protocol.paused
                } else if !selected {
                    "Thread"
                } else {
                    "Running"
                };
                let end = badge(
                    &p,
                    Pos2::new(right - 12., y),
                    reason,
                    mix(BG(), FG(), 0.16),
                    FG(),
                    3,
                );
                label(&p, text_rect(hit, x + 48., end - 8.), &title, font(13.), fg);
                if clicked {
                    if open {
                        self.debugger.view.collapsed_threads.insert(id);
                    } else {
                        self.debugger.view.collapsed_threads.remove(&id);
                        if !selected {
                            self.select_debug_thread(id);
                        }
                    }
                }
            }
            Row::Frame(id, func, file, line) => {
                if !simple {
                    vline(&p, hit, x + 16.5, mix(BG(), FG(), 0.3));
                }
                let col = self.debugger.protocol.columns.get(&id);
                let location = col
                    .map(|c| format!("{line}:{c}"))
                    .unwrap_or_else(|| line.to_string());
                let end = badge(
                    &p,
                    Pos2::new(right - 12., y),
                    &location,
                    if current {
                        BADGE()
                    } else {
                        mix(BG(), BADGE(), 0.56)
                    },
                    fg,
                    9,
                );
                let source = file.as_deref().map(name).unwrap_or_default();
                let w = (text_width(&p, &source, font(13.)) + 2.).min(hit.width() * 0.36);
                label(
                    &p,
                    text_rect(hit, x + if simple { 30. } else { 38. }, end - w - 16.),
                    &func,
                    mono(13.),
                    fg,
                );
                label(
                    &p,
                    text_rect(hit, end - w - 8., end - 4.),
                    &source,
                    font(13.),
                    if current { fg } else { FG_DIM() },
                );
                if let Some(file) = file {
                    response.on_hover_text(file.display().to_string());
                }
                if clicked {
                    self.select_frame(id, true);
                }
            }
            Row::File(path) => {
                label(
                    &p,
                    text_rect(hit, x + 29., right - 5.),
                    &name(&path),
                    font(13.),
                    fg,
                );
                response.on_hover_text(path.display().to_string());
                if clicked && path.is_file() {
                    self.open_here(path, false);
                }
            }
            Row::Point(path, line) => {
                let enabled = !self
                    .disabled_breakpoints
                    .get(&path)
                    .is_some_and(|v| v.contains(&line));
                let on = enabled && !self.debugger.muted;
                let failed = self.debugger.failed.get(&(path.clone(), line));
                let color = if on {
                    Color32::from_rgb(0xe5, 0x14, 0x00)
                } else {
                    FG_DIM()
                };
                let point = Pos2::new(x + 21., y);
                if failed.is_some() || !on {
                    p.circle_stroke(point, 3.8, Stroke::new(1.4, color));
                } else {
                    p.circle_filled(point, 4., color);
                    if self
                        .breakpoint_conditions
                        .get(&path)
                        .is_some_and(|c| c.contains_key(&line))
                    {
                        p.line_segment(
                            [point - Vec2::X * 2.5, point + Vec2::X * 2.5],
                            Stroke::new(1.2, BG()),
                        );
                    }
                }
                check(&p, Pos2::new(x + 39., y), enabled);
                let end = badge(
                    &p,
                    Pos2::new(right - 10., y),
                    &line.to_string(),
                    if current {
                        BADGE()
                    } else {
                        mix(BG(), BADGE(), 0.56)
                    },
                    fg,
                    9,
                );
                let actions = hovered || current;
                if actions {
                    for (dx, icon) in [(11., icons::CLOSE), (30., icons::EDIT)] {
                        p.text(
                            Pos2::new(end - dx, y),
                            Align2::CENTER_CENTER,
                            icon.to_string(),
                            font(16.),
                            fg,
                        );
                    }
                }
                label(
                    &p,
                    text_rect(hit, x + 52., end - if actions { 40. } else { 6. }),
                    &name(&path),
                    font(13.),
                    if on { fg } else { FG_DIM() },
                );
                let hint = self
                    .breakpoint_conditions
                    .get(&path)
                    .and_then(|c| c.get(&line))
                    .or(failed);
                response.clone().on_hover_text(format!(
                    "{}:{line}  {}",
                    path.display(),
                    hint.map(String::as_str).unwrap_or("")
                ));
                if response.secondary_clicked() {
                    self.debug_popup(ui.ctx(), at, Menu::Breakpoint(path, line));
                } else if clicked {
                    if at.x < x + 49. {
                        self.toggle_disabled(&path, line);
                    } else if at.x < end && at.x >= end - 20. {
                        self.set_breakpoint_state(path, line);
                    } else if at.x < end && at.x >= end - 40. {
                        self.edit_condition(path, line);
                    } else {
                        self.reveal_debug_location(path, line, 1);
                    }
                }
            }
            Row::Exception(i, title, enabled) => {
                check(&p, Pos2::new(x + 39., y), enabled);
                label(
                    &p,
                    text_rect(hit, x + 52., right - 6.),
                    &title,
                    font(13.),
                    fg,
                );
                if clicked && let Some(item) = self.debugger.protocol.exceptions.get_mut(i) {
                    item.2 = !item.2;
                    self.send_exceptions();
                }
            }
            Row::Function(i, title) => {
                p.text(
                    Pos2::new(x + 21., y),
                    Align2::CENTER_CENTER,
                    "\u{ea8c}",
                    font(16.),
                    fg,
                );
                label(
                    &p,
                    text_rect(hit, x + 38., right - 24.),
                    &title,
                    mono(13.),
                    fg,
                );
                if hovered {
                    p.text(
                        Pos2::new(right - 13., y),
                        Align2::CENTER_CENTER,
                        icons::CLOSE.to_string(),
                        font(16.),
                        fg,
                    );
                }
                if clicked && at.x > right - 25. {
                    self.function_breakpoints.remove(i);
                    if let Some(client) = &mut self.debug_client {
                        client.clear_function_breakpoint(&title);
                    }
                    self.send_functions();
                }
            }
            Row::Edit => {}
        }
    }
}
