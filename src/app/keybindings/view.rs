use super::*;
use controls::{label, search_field, text_width, tool_button};
use resolver::{display, strokes};

fn field_id() -> egui::Id {
    egui::Id::unique("keybindings-filter")
}

fn cap_width(p: &egui::Painter, keys: &str) -> f32 {
    let mut width = 0.;
    for (i, stroke) in keys.split_whitespace().enumerate() {
        if i > 0 {
            width += 6.;
        }
        for (j, key) in stroke.split('+').enumerate() {
            if j > 0 {
                width += 13.;
            }
            width += (text_width(p, key, font(11.)).ceil() + 10.).max(24.);
        }
    }
    width
}

fn recorded(old: &str, new: &str) -> String {
    if !old.is_empty() && !old.contains(' ') {
        format!("{old} {new}")
    } else {
        new.to_owned()
    }
}

#[derive(Default)]
struct Filter {
    command: String,
    keys: String,
    source: String,
    extension: String,
    text: String,
    exact: bool,
}
impl Filter {
    fn parse(query: &str) -> Self {
        let q = query.trim().to_lowercase();
        let mut f = Self::default();
        let mut words = vec![];
        let mut quoted = false;
        for word in q.split_whitespace() {
            if let Some(id) = word.strip_prefix("@command:") {
                f.command = id.to_owned();
            } else if let Some(src) = word.strip_prefix("@source:") {
                f.source = src.to_owned();
            } else if let Some(ext) = word.strip_prefix("@ext:") {
                f.extension = ext.to_owned();
            } else if word.starts_with("@keybinding:") || word.starts_with('"') || quoted {
                let val = word.trim_start_matches("@keybinding:");
                quoted = (quoted || val.starts_with('"')) && !val.ends_with('"');
                if val.starts_with('"') {
                    f.exact = true;
                }
                if !f.keys.is_empty() {
                    f.keys.push(' ');
                }
                f.keys.push_str(val.trim_matches('"'));
            } else {
                words.push(word);
            }
        }
        f.keys = normalize(&f.keys);
        f.text = words.join(" ");
        f
    }

    fn matches(&self, r: &Row) -> bool {
        let source = match self.source.as_str() {
            "" => true,
            "default" | "system" => r.source == Source::System,
            "extension" => matches!(r.source, Source::Extension(_)),
            "user" => matches!(r.source, Source::User(_)) || r.modified && r.key.is_empty(),
            _ => false,
        };
        if !source
            || !self.command.is_empty() && r.id.to_lowercase() != self.command
            || !self.extension.is_empty()
                && !matches!(&r.source,Source::Extension(id) if id.to_lowercase()==self.extension)
            || !self.keys.is_empty()
                && !(if self.exact {
                    r.key == self.keys
                } else {
                    r.key.contains(&self.keys)
                })
        {
            return false;
        }
        if self.text.is_empty() {
            return true;
        }
        let haystack = format!(
            "{} {} {} {} {}",
            r.title,
            r.key,
            r.id,
            r.when,
            r.source.name()
        )
        .to_lowercase();
        self.text
            .split_whitespace()
            .all(|term| haystack.contains(term))
    }
}

impl VSCodeClone {
    // When docked, leave ordinary window commands (notably Ctrl+W) with the
    // workbench while the input box and list own their navigation keys.
    pub(in crate::app) fn shortcut_editor_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.bindings.busy() {
            return true;
        }
        let mods = controls::key_modifiers(ctx);
        if mods.command && ctx.input(|i| i.key_pressed(Key::F)) {
            self.settings.focus = true;
            self.bindings.selected = None;
            return true;
        }
        if self.bindings.selected.is_some()
            && mods.command
            && ctx.input(|i| {
                i.key_pressed(Key::K)
                    || i.key_pressed(Key::A)
                    || i.key_pressed(Key::E)
                    || i.key_pressed(Key::C)
            })
        {
            return true;
        }
        if self.settings.is_open() {
            return false;
        }
        if ctx.memory(|m| m.has_focus(field_id()))
            && (!mods.command
                || ctx.input(|i| {
                    [Key::A, Key::X, Key::C, Key::V, Key::Z, Key::Y]
                        .iter()
                        .any(|k| i.key_pressed(*k))
                }))
        {
            return true;
        }
        !mods.command
            && ctx.input(|i| {
                [Key::Enter, Key::ArrowDown, Key::ArrowUp, Key::Delete]
                    .iter()
                    .any(|k| i.key_pressed(*k))
            })
    }

    fn shortcut_action(&mut self, ctx: &egui::Context, row: Row, action: &str) {
        match action {
            "copy" | "id" | "title" => ctx.copy_text(match action {
                "id" => row.id,
                "title" => row.title,
                _ => serde_json::to_string_pretty(&row.json()).unwrap_or_default(),
            }),
            "edit" | "add" | "when" => {
                let text = if action == "when" {
                    row.when.clone()
                } else {
                    String::new()
                };
                self.bindings.capture = Some(Capture {
                    row,
                    text,
                    when: action == "when",
                    add: action == "add",
                    opening: true,
                });
                ctx.memory_mut(|m| m.surrender_focus(field_id()));
                ctx.request_repaint();
            }
            "remove" | "reset" => {
                let op = if action == "reset" {
                    Change::Reset
                } else {
                    Change::Remove
                };
                if let Err(e) = self.change_binding(&row, op) {
                    self.bindings.error = e;
                }
            }
            "same" => {
                self.bindings.query = format!("\"{}\"", row.key);
                self.settings.focus = true;
            }
            _ => {}
        }
    }

    fn binding_capture(&mut self, ui: &mut Ui, rect: Rect, all: &[Row]) {
        let Some(mut cap) = self.bindings.capture.take() else {
            return;
        };
        let popup = Rect::from_center_size(
            rect.center() + Vec2::Y * 22.,
            Vec2::new((rect.width() - 18.).clamp(32., 422.), 134.),
        );
        let p = ui.painter().clone();
        controls::popup(&p, popup);
        ui.interact(popup, ui.scope_id().with("record-keys"), Sense::hover());
        let title = if cap.when {
            "Enter a when expression and then press ENTER."
        } else {
            "Press desired key combination and then press ENTER."
        };
        let y = popup.top();
        let center = |dy| Pos2::new(popup.center().x, y + dy);
        p.with_clip_rect(popup)
            .text(center(20.), Align2::CENTER_CENTER, title, font(13.), FG());
        let field = Rect::from_center_size(center(55.), Vec2::new(popup.width() - 22., 30.));
        let mut commit = false;
        if !cap.opening {
            if ui.input(|i| {
                i.key_pressed(Key::Escape)
                    || i.pointer.any_pressed()
                        && i.pointer
                            .interact_pos()
                            .is_some_and(|pos| !popup.contains(pos))
            }) {
                return;
            }
            if cap.when {
                commit = ui.input(|i| i.key_pressed(Key::Enter));
            } else {
                for (_, key) in ui.input(|i| strokes(&i.events)) {
                    if key == "enter" {
                        commit = !cap.text.is_empty();
                        break;
                    }
                    cap.text = recorded(&cap.text, &key);
                }
            }
        }
        if cap.when {
            search_field(
                ui,
                field,
                &mut cap.text,
                egui::Id::unique("keybinding-when"),
                "When",
                7.,
                cap.opening,
                "",
            );
            label(
                &p,
                Rect::from_center_size(center(91.), field.size()),
                &cap.row.title,
                font(12.),
                FG_DIM(),
            );
        } else {
            p.rect_filled(field, 4, BG());
            p.rect_stroke(
                field,
                4,
                Stroke::new(1., controls::focus_border()),
                StrokeKind::Inside,
            );
            p.text(
                field.center(),
                Align2::CENTER_CENTER,
                &cap.text,
                font(14.),
                FG(),
            );
            if !cap.text.is_empty() {
                let keys = display(&cap.text);
                controls::keycaps(
                    &p.with_clip_rect(popup),
                    center(89.) + Vec2::X * cap_width(&p, &keys) * 0.5,
                    &keys,
                    FG(),
                );
                let conflicts = all
                    .iter()
                    .filter(|r| r.key == cap.text && r.id != cap.row.id)
                    .count();
                if conflicts > 0 {
                    let text = if conflicts == 1 {
                        "1 existing command has this keybinding".to_owned()
                    } else {
                        format!("{conflicts} existing commands have this keybinding")
                    };
                    let link = p.text(center(114.), Align2::CENTER_CENTER, text, font(12.), LINK());
                    if ui
                        .interact(link, ui.scope_id().with("conflicting-keys"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.bindings.query = format!("\"{}\"", cap.text);
                        return;
                    }
                }
            }
        }
        cap.opening = false;
        if commit {
            let op = if cap.when {
                Change::Set(&cap.row.key, cap.text.trim())
            } else if cap.add {
                Change::Add(&cap.text)
            } else {
                Change::Set(&cap.text, &cap.row.when)
            };
            if let Err(e) = self.change_binding(&cap.row, op) {
                self.bindings.error = e;
            }
        } else {
            self.bindings.capture = Some(cap);
        }
    }

    fn binding_menu(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(mut popup) = self.bindings.menu.take() else {
            return;
        };
        let has = !popup.row.key.is_empty();
        let items = [
            ("Copy", "copy", "Ctrl+C", true),
            ("Copy Command ID", "id", "", true),
            ("Copy Command Title", "title", "", true),
            ("", "sep", "", false),
            ("Change Keybinding...", "edit", "Enter", true),
            ("Add Keybinding...", "add", "Ctrl+K Ctrl+A", true),
            ("", "sep", "", false),
            ("Remove Keybinding", "remove", "Del", has),
            ("Reset Keybinding", "reset", "", popup.row.modified),
            ("", "sep", "", false),
            ("Change When Expression", "when", "Ctrl+K Ctrl+E", has),
            ("", "sep", "", false),
            ("Show Same Keybindings", "same", "", has),
        ];
        if let Some(action) = controls::context_menu(
            ui,
            rect,
            popup.origin,
            "shortcut-context",
            &items,
            popup.opening,
        ) {
            self.shortcut_action(ui.ctx(), popup.row, action);
        } else {
            popup.opening = false;
            self.bindings.menu = Some(popup);
        }
    }

    fn binding_filter(&mut self, ui: &mut Ui, field: Rect, locked: bool) {
        let focus = !ui.is_sizing_pass() && std::mem::take(&mut self.settings.focus);
        let state = &mut self.bindings;
        if focus {
            state.selected = None;
        }
        if state.recording {
            for (_, k) in ui.input(|i| strokes(&i.events)) {
                if k == "escape" || k == "enter" {
                    state.recording = false;
                    break;
                }
                let old = state.query.trim_matches('"');
                state.query = format!("\"{}\"", recorded(old, &k));
            }
            ui.painter().rect_filled(field, 4, BG());
            ui.painter()
                .rect_stroke(field, 4, Stroke::new(1., ERROR()), StrokeKind::Inside);
            label(
                ui.painter(),
                Rect::from_min_max(field.min + Vec2::X * 8., field.max - Vec2::X * 85.),
                if state.query.is_empty() {
                    "Recording Keys. Press Escape to stop."
                } else {
                    &state.query
                },
                font(14.),
                FG(),
            );
        } else {
            search_field(
                ui,
                field,
                &mut state.query,
                field_id(),
                "Type to search in keybindings",
                85.,
                focus,
                &state.error,
            );
        }
        let right = field.right_center();
        if tool_button(
            ui,
            right - Vec2::X * 77.,
            icons::KEYBOARD,
            "Record Keys",
            state.recording,
            !locked,
        ) {
            state.recording ^= true;
            state.query.clear();
            ui.memory_mut(|m| m.surrender_focus(field_id()));
        }
        if tool_button(
            ui,
            right - Vec2::X * 51.,
            icons::SORT_PRECEDENCE,
            "Sort by Precedence",
            state.sort,
            !locked,
        ) {
            state.sort ^= true;
            state.scroll = 0.;
            state.selected = None;
        }
        if tool_button(
            ui,
            right - Vec2::X * 26.,
            icons::CLEAR_ALL,
            "Clear Keybindings Search Input",
            false,
            !state.query.is_empty() && !locked,
        ) {
            state.recording = false;
            state.query.clear();
            self.settings.focus = true;
        }
        if state.query != state.previous {
            state.selected = None;
            state.scroll = 0.;
            state.previous = state.query.clone();
        }
    }
    pub(in crate::app) fn draw_keybindings_editor(&mut self, ui: &mut Ui, rect: Rect) {
        if rect.width() < 64. || rect.height() < 84. {
            return;
        }
        self.bindings.reload();
        let locked = self.bindings.menu.is_some() || self.bindings.capture.is_some();
        let pad = if rect.width() > 440. { 27. } else { 8. };
        let field = Rect::from_min_size(
            rect.min + Vec2::new(pad, 11.),
            Vec2::new(rect.width() - pad - 10., 30.),
        );
        let p = ui.painter().clone();
        let id = field_id();
        let can_move = !locked && !self.bindings.recording;
        let down =
            can_move && ui.input(|i| i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::Tab));
        let up = can_move && ui.input(|i| i.key_pressed(Key::ArrowUp));
        let enter = can_move && ui.input(|i| i.key_pressed(Key::Enter));
        if down || up || enter {
            ui.memory_mut(|m| m.surrender_focus(id));
        }
        self.binding_filter(ui, field, locked);
        let mut dy = 52.;
        if !self.bindings.error.is_empty() {
            label(
                &p,
                Rect::from_min_size(field.left_bottom(), Vec2::new(field.width(), 24.)),
                &self.bindings.error,
                font(12.),
                ERROR(),
            );
            dy += 20.;
        }
        let header = Rect::from_min_size(
            rect.min + Vec2::new(pad, dy),
            Vec2::new(rect.width() - pad, 30.),
        );
        let port = Rect::from_min_max(header.left_bottom(), rect.max);
        if !port.is_positive() {
            return;
        }
        let left = header.left();
        let w = header.width();
        let narrow = w < 445.;
        let x = [
            left + if narrow { 26. } else { 50. },
            left + w * if narrow { 0.53 } else { 0.30 } + if narrow { 0. } else { 50. },
            if narrow {
                rect.right()
            } else {
                left + w * 0.50 + 50.
            },
            if narrow {
                rect.right()
            } else {
                (left + w * 0.85 + 50.).min(rect.right() - 80.)
            },
            rect.right(),
        ];
        let cell = |row: Rect, i: usize| {
            Rect::from_min_max(
                Pos2::new(x[i], row.top()),
                Pos2::new(x[i + 1] - 9., row.bottom()),
            )
        };
        let stripe = mix(EDITOR_BG(), BG(), 0.86);
        p.rect_filled(header, 0, stripe);
        for (i, h) in ["Command", "Keybinding", "When", "Source"]
            .iter()
            .enumerate()
        {
            label(&p, cell(header, i), h, bold(13.), FG());
        }
        let filter = Filter::parse(&self.bindings.query);
        let all = self.binding_rows();
        let mut filtered = all
            .iter()
            .filter(|row| filter.matches(row))
            .collect::<Vec<_>>();
        if !self.bindings.sort {
            filtered.sort_by_cached_key(|r| (r.key.is_empty(), r.title.to_lowercase()));
        }
        let mut offsets = vec![0.];
        for r in &filtered {
            let details = !filter.text.is_empty() && r.id.to_lowercase().contains(&filter.text);
            offsets.push(offsets.last().unwrap() + if details { 40. } else { 24. });
        }
        let height = *offsets.last().unwrap();
        let state = &mut self.bindings;
        let mut action = None;
        let max = filtered.len().saturating_sub(1);
        let focus = ui.memory(|m| m.has_focus(id));
        if focus {
            state.selected = None;
        }
        if !filtered.is_empty() && can_move {
            if down || enter && state.selected.is_none() {
                state.selected = Some(state.selected.map_or(0, |i| (i + 1).min(max)));
            } else if up {
                state.selected = state.selected.and_then(|i| i.checked_sub(1));
                if state.selected.is_none() {
                    self.settings.focus = true;
                }
            }
            if let Some(i) = state.selected.as_mut() {
                *i = (*i).min(max);
                if ui.input(|i| i.key_pressed(Key::End)) {
                    *i = max;
                }
                if ui.input(|i| i.key_pressed(Key::Home)) {
                    *i = 0;
                }
                let page = (port.height() / 24.).max(1.) as usize;
                if ui.input(|i| i.key_pressed(Key::PageDown)) {
                    *i = (*i + page).min(max);
                }
                if ui.input(|i| i.key_pressed(Key::PageUp)) {
                    *i = i.saturating_sub(page);
                }
                if ui.input(|i| {
                    [
                        Key::PageDown,
                        Key::PageUp,
                        Key::End,
                        Key::Home,
                        Key::ArrowDown,
                        Key::ArrowUp,
                        Key::Tab,
                    ]
                    .iter()
                    .any(|k| i.key_pressed(*k))
                }) {
                    state.scroll = state
                        .scroll
                        .max(offsets[*i + 1] - port.height())
                        .min(offsets[*i]);
                }
                let row = filtered[*i];
                let mut a = "";
                for (_, key) in ui.input(|i| strokes(&i.events)) {
                    a = match key.as_str() {
                        "ctrl+k" => {
                            state.prefix = Some((key, Instant::now()));
                            ""
                        }
                        "ctrl+a" | "ctrl+e"
                            if state
                                .prefix
                                .take()
                                .is_some_and(|(_, at)| at.elapsed().as_secs_f32() < 5.) =>
                        {
                            if key == "ctrl+a" { "add" } else { "when" }
                        }
                        "delete" if !row.key.is_empty() => "remove",
                        "ctrl+c" => "copy",
                        "enter" => "edit",
                        _ => a,
                    };
                }
                if !a.is_empty() {
                    action = Some((row.clone(), a));
                }
            }
        }
        if ui.rect_contains_pointer(port) && !locked {
            state.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        state.scroll = state.scroll.clamp(0., (height - port.height()).max(0.));
        let clip = p.with_clip_rect(port);
        if filtered.is_empty() {
            clip.text(
                port.center_top() + Vec2::Y * 38.,
                Align2::CENTER_CENTER,
                "No keybindings found",
                font(13.),
                FG_DIM(),
            );
        }
        for (idx, r) in filtered.iter().enumerate() {
            let y = port.top() + offsets[idx] - state.scroll;
            if y > port.bottom() {
                break;
            }
            let h = offsets[idx + 1] - offsets[idx];
            if y + h < port.top() {
                continue;
            }
            let row = Rect::from_min_size(Pos2::new(left, y), Vec2::new(w, h));
            let resp = ui.interact(
                port.intersect(row),
                ui.scope_id().with(("keybinding-row", idx)),
                Sense::click(),
            );
            let hover = resp.hovered() && !locked;
            if !locked && (resp.clicked() || resp.secondary_clicked() || resp.double_clicked()) {
                state.selected = Some(idx);
                ui.memory_mut(|m| m.surrender_focus(id));
                if resp.secondary_clicked() {
                    state.menu = Some(Popup {
                        row: (*r).clone(),
                        origin: resp.interact_pointer_pos().unwrap_or(row.left_bottom()),
                        opening: true,
                    });
                } else if resp.double_clicked()
                    || resp.interact_pointer_pos().is_some_and(|pos| pos.x < x[0])
                {
                    let edit_when = resp
                        .interact_pointer_pos()
                        .is_some_and(|pos| cell(row, 2).contains(pos))
                        && !r.key.is_empty();
                    action = Some(((*r).clone(), if edit_when { "when" } else { "edit" }));
                }
            }
            let selected = state.selected == Some(idx);
            if selected || hover || idx % 2 != 0 {
                clip.rect_filled(
                    row,
                    4,
                    if selected {
                        SELECTION()
                    } else if hover {
                        HOVER()
                    } else {
                        stripe
                    },
                );
            }
            if selected {
                clip.rect_stroke(
                    row,
                    4,
                    Stroke::new(1., controls::focus_border()),
                    StrokeKind::Inside,
                );
            }
            if hover || selected {
                clip.text(
                    Pos2::new(x[0] - 17., row.center().y),
                    Align2::CENTER_CENTER,
                    if r.key.is_empty() {
                        icons::ADD
                    } else {
                        icons::EDIT
                    }
                    .to_string(),
                    font(16.),
                    FG(),
                );
            }
            let cmd = cell(row, 0);
            let main = if h > 24. {
                Rect::from_min_size(cmd.min, Vec2::new(cmd.width(), 21.))
            } else {
                cmd
            };
            picker::match_label(&clip, main, &r.title, &filter.text, FG(), selected);
            if h > 24. {
                label(
                    &clip,
                    Rect::from_min_max(cmd.min + Vec2::Y * 18., cmd.max - Vec2::Y * 2.),
                    &r.id,
                    mono(12.),
                    FG_DIM(),
                );
            }
            let caps = cell(row, 1);
            let keys = display(&r.key);
            controls::keycaps(
                &clip.with_clip_rect(caps),
                caps.left_center() + Vec2::X * cap_width(&clip, &keys),
                &keys,
                FG(),
            );
            label(
                &clip,
                cell(row, 2),
                if r.when.is_empty() { "-" } else { &r.when },
                mono(12.),
                FG_DIM(),
            );
            label(&clip, cell(row, 3), r.source.name(), font(13.), FG());
        }
        controls::scrollbar(ui, id.with("scroll"), port, height, &mut state.scroll);
        if let Some((row, a)) = action {
            self.shortcut_action(ui.ctx(), row, a);
        }
        self.binding_menu(ui, rect);
        self.binding_capture(ui, rect, &all);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_by_command_source_and_exact_chord() {
        let row = system_rows()
            .iter()
            .find(|r| r.key == "ctrl+k ctrl+s")
            .unwrap();
        assert!(
            Filter::parse("@source:default @command:workbench.action.openGlobalKeybindings")
                .matches(row)
        );
        assert!(Filter::parse("@keybinding:\"Ctrl+K Ctrl+S\"").matches(row));
        assert!(!Filter::parse("\"ctrl+s\"").matches(row));
        assert!(Filter::parse("open shortcuts").matches(row));
        assert!(!Filter::parse("@source:user").matches(row));
    }
}
