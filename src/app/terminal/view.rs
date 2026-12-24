use super::*;
use controls::{label, scrollbar, tool_button};
use screen::{Display, Geometry};

pub(super) enum Menu {
    Terminal,
    Profiles,
    Join,
    Recent,
    Paste(u64, String),
}

fn grip(ui: &mut Ui, id: egui::Id, sash: Rect) -> Option<f32> {
    let resp = ui
        .interact(sash, id, Sense::drag())
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let color = if resp.hovered() || resp.dragged() {
        controls::focus_border()
    } else {
        BORDER()
    };
    let width = if resp.hovered() || resp.dragged() {
        3.
    } else {
        1.
    };
    ui.painter().line_segment(
        [sash.center_top(), sash.center_bottom()],
        Stroke::new(width, color),
    );
    if resp.dragged() {
        resp.interact_pointer_pos().map(|p| p.x)
    } else {
        None
    }
}

fn render_scroll(ui: &mut Ui, session: &mut Session, body: Rect) {
    let term = &mut session.term;
    let total = term.total_lines();
    let count = term.screen_lines();
    let history = total - count;
    let offset = term.grid().display_offset();
    let x = body.right() - 10.;
    let track = Rect::from_min_max(Pos2::new(x, body.top()), body.max);
    let p = ui.painter().clone();
    p.line_segment(
        [track.left_top(), track.left_bottom()],
        Stroke::new(1., INPUT_BORDER()),
    );
    if history == 0 {
        return;
    }
    let mut value = history.saturating_sub(offset) as f32;
    let h = (track.height() * count as f32 / total as f32)
        .max(16.)
        .min(track.height());
    let span = (track.height() - h).max(1.);
    let y = track.top() + value / history as f32 * span;
    let thumb = Rect::from_min_size(Pos2::new(x + 1., y), Vec2::new(9., h));
    let id = ui.scope_id().with(("term-thumb", session.id));
    let r = ui.interact(track, id, Sense::click_and_drag());
    if let Some(pos) = r.interact_pointer_pos() {
        if r.drag_started() {
            let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            let distance = if thumb.contains(start) {
                start.y - y
            } else {
                h / 2.
            };
            ui.data_mut(|d| d.insert_temp(id, distance));
        }
        if r.dragged() || r.clicked() {
            let distance = if r.clicked() {
                h / 2.
            } else {
                ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(h / 2.)
            };
            value = ((pos.y - track.top() - distance) / span).clamp(0., 1.) * history as f32;
            let target = history as i32 - value.round() as i32;
            term.scroll_display(Scroll::Delta(target - offset as i32));
            ui.ctx().request_repaint();
        }
    }
    let color = mix(
        BG(),
        FG_DIM(),
        if r.dragged() {
            0.8
        } else if r.hovered() {
            0.65
        } else {
            0.36
        },
    );
    p.rect_filled(thumb, 0, color);
}

impl VSCodeClone {
    pub(in crate::app) fn draw_terminal_body(&mut self, ui: &mut Ui, mut body: Rect) {
        self.terminals.anchor = body.left_top() + Vec2::new(16., 8.);
        let count = self.terminals.count();
        if count == 0 {
            return;
        }
        if count > 1
            && body.width() > 130.
            && self.custom_setting("terminal.integrated.tabs.enabled", true)
        {
            let max = (body.width() - 110.).min(body.width() * 0.45);
            let width = self
                .terminals
                .list_width
                .unwrap_or(119.)
                .clamp(34.0f32.min(max), max);
            let list = Rect::from_min_max(Pos2::new(body.right() - width, body.top()), body.max);
            let sash = Rect::from_center_size(list.left_center(), Vec2::new(5., list.height()));
            if let Some(x) = grip(ui, ui.scope_id().with("tabs-sash"), sash) {
                self.terminals.list_width = Some((body.right() - x).clamp(30., max));
            }
            body.max.x = list.left();
            self.draw_session_tabs(ui, list);
        }
        let group = self.terminals.members(self.active_terminal);
        let panes = group.len();
        if panes == 0 {
            return;
        }
        let font = self
            .num_setting("terminal.integrated.fontSize", 14.)
            .clamp(6., 64.);
        let line_height = self
            .num_setting("terminal.integrated.lineHeight", 1.)
            .clamp(1., 3.);
        let style = self.str_setting("terminal.integrated.cursorStyle", "block");
        let blink = self.custom_setting("terminal.integrated.cursorBlinking", false);
        let integrate = self.custom_setting("terminal.integrated.shellIntegration.enabled", true);
        let copy_on_select = self.custom_setting("terminal.integrated.copyOnSelection", false);
        let pane_id = self.terminals.sessions[group.start].group;
        self.terminals.group_width = body.width();
        let positions = self
            .terminals
            .boundaries(pane_id, panes, body.width())
            .into_iter()
            .map(|pct| (body.left() + pct * body.width()).round())
            .collect::<Vec<_>>();
        let use_split = panes > 1 && body.width() / panes as f32 >= 64.;
        let mut menu = None;
        let mut activate = None;
        let mut open = None;
        for (i, index) in group.enumerate() {
            let active = index == self.active_terminal;
            if !active && !use_split {
                continue;
            }
            let mut rect = body;
            if use_split {
                rect.min.x = positions[i];
                rect.max.x = positions[i + 1];
            }
            if !rect.is_positive() {
                continue;
            }
            let g = Geometry::new(ui, rect, font, line_height);
            let overlay = active && self.terminals.find.open;
            let s = &mut self.terminals.sessions[index];
            s.resize(g.size);
            s.start_if_pending();
            let allow = self.terminals.menu.is_none()
                && self.terminals.rename.is_none()
                && !self.trust_dialog_open
                && !(overlay && ui.rect_contains_pointer(find::Search::rect(rect)));
            let action = if allow {
                s.mouse(ui, g, copy_on_select)
            } else {
                input::MouseAction::default()
            };
            if let Some(text) = action.copy {
                ui.ctx().copy_text(text);
            }
            if action.focus {
                activate = Some(index);
            }
            if action.menu.is_some() {
                menu = action.menu;
            }
            if action.open.is_some() {
                open = action.open;
            }
            let focused =
                active && self.terminal_focused && !self.command_palette && ui.input(|i| i.focused);
            screen::draw(
                ui,
                g,
                s,
                Display {
                    focused,
                    style: &style,
                    blink,
                    find: overlay.then_some(&self.terminals.find),
                    link: action.link,
                    integrate,
                },
            );
            render_scroll(ui, s, rect);
            if overlay {
                self.terminals.find.draw(ui, rect, s);
            }
        }
        if use_split {
            for (i, &x) in positions.iter().enumerate().take(panes).skip(1) {
                let sash = Rect::from_center_size(
                    Pos2::new(x, body.center().y),
                    Vec2::new(5., body.height()),
                );
                if let Some(pos) = grip(ui, ui.scope_id().with(("terminal-sash", pane_id, i)), sash)
                {
                    self.terminals.resize_boundary(
                        pane_id,
                        i,
                        pos - body.left(),
                        body.width(),
                        panes,
                    );
                }
            }
        }
        if let Some(index) = activate {
            if index != self.active_terminal {
                self.switch_terminal(index);
            }
            self.terminal_focused = true;
            self.editor_focused = false;
            self.editor_focus_request = false;
            ui.memory_mut(|m| m.stop_text_input());
        }
        if let Some(pos) = menu {
            self.terminals.menu = Some((pos, Menu::Terminal));
            self.mark_popup_open(ui.ctx());
        }
        match open {
            Some(input::Link::Url(url)) => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
            Some(input::Link::File(path, at)) => {
                self.terminal_focused = false;
                self.panel_maximized = false;
                self.open_at(path, at, false);
            }
            None => {}
        }
    }

    fn draw_session_tabs(&mut self, ui: &mut Ui, list: Rect) {
        let port = list.shrink2(Vec2::new(4., 3.));
        if !port.is_positive() {
            return;
        }
        let p = ui.painter().with_clip_rect(port);
        let deck = &mut self.terminals;
        let height = deck.count() as f32 * 22.;
        if deck.reveal {
            let y = self.active_terminal as f32 * 22.;
            deck.tabs_offset = deck.tabs_offset.min(y).max(y + 22. - port.height());
            deck.reveal = false;
        }
        if ui.rect_contains_pointer(port) {
            deck.tabs_offset -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        deck.tabs_offset = deck.tabs_offset.clamp(0., (height - port.height()).max(0.));
        let mut selected = None;
        let mut kill = None;
        let mut split = None;
        let mut menu = None;
        for (i, s) in deck.sessions.iter().enumerate() {
            let r = Rect::from_min_size(
                port.min + Vec2::Y * (i as f32 * 22. - deck.tabs_offset),
                Vec2::new(port.width(), 22.),
            );
            if !r.intersects(port) {
                continue;
            }
            let active = i == self.active_terminal;
            let hovered = ui.rect_contains_pointer(r);
            let actions = hovered && r.width() > 80.;
            let mut area = r.intersect(port);
            if actions {
                area.max.x -= 44.;
            }
            let resp = ui.interact(
                area,
                ui.scope_id().with(("terminal-tab", s.id)),
                Sense::click(),
            );
            if active || hovered {
                p.rect_filled(r, 4, if active { ACTIVE() } else { HOVER() });
            }
            let group = deck.members(i);
            let nested = group.len() > 1 && r.width() > 62.;
            let color = if active { FG_BRIGHT() } else { FG() };
            let x = if nested { 28. } else { 16. };
            if nested {
                let glyph = if i == group.start {
                    "┌"
                } else if i == group.end - 1 {
                    "└"
                } else {
                    "├"
                };
                p.text(
                    r.left_center() + Vec2::X * 13.,
                    Align2::CENTER_CENTER,
                    glyph,
                    mono(13.),
                    FG(),
                );
            }
            p.text(
                r.left_center() + Vec2::X * x,
                Align2::CENTER_CENTER,
                icons::TERMINAL.to_string(),
                font(16.),
                color,
            );
            if r.width() > 60. {
                label(
                    &p,
                    Rect::from_min_max(
                        r.min + Vec2::new(x + 12., -1.),
                        Pos2::new(area.right(), r.bottom() - 1.),
                    ),
                    &s.label(),
                    font(13.),
                    color,
                );
            }
            if resp.clicked() {
                selected = Some(i);
            }
            if resp.middle_clicked() {
                kill = Some(i);
            }
            if resp.secondary_clicked() {
                selected = Some(i);
                menu = resp.interact_pointer_pos();
            }
            resp.on_hover_text(format!(
                "{}\n{}",
                if s.title.is_empty() {
                    s.label()
                } else {
                    s.title.clone()
                },
                s.profile.cwd.display()
            ));
            if actions {
                ui.push_id(s.id, |ui| {
                    if tool_button(
                        ui,
                        r.right_center() - Vec2::X * 33.,
                        icons::SPLIT_HORIZONTAL,
                        "Split Terminal",
                        false,
                        true,
                    ) {
                        split = Some(i);
                    }
                    if tool_button(
                        ui,
                        r.right_center() - Vec2::X * 11.,
                        icons::TRASH,
                        "Kill Terminal",
                        false,
                        true,
                    ) {
                        kill = Some(i);
                    }
                });
            }
        }
        scrollbar(
            ui,
            ui.scope_id().with("scroll-sessions"),
            port,
            height,
            &mut deck.tabs_offset,
        );
        if let Some(i) = kill {
            self.kill_terminal_at(i);
        } else if let Some(i) = split {
            self.switch_terminal(i);
            self.split_terminal();
        } else if let Some(i) = selected {
            self.switch_terminal(i);
        }
        if let Some(pos) = menu {
            self.mark_popup_open(ui.ctx());
            self.terminals.menu = Some((pos, Menu::Terminal));
        }
    }
}
impl VSCodeClone {
    pub(in crate::app) fn show_terminal_profiles(&mut self, ctx: &egui::Context) {
        let r = ctx.content_rect();
        self.mark_popup_open(ctx);
        self.terminals.menu = Some((
            Pos2::new(r.center().x - 118., r.top() + 40.),
            Menu::Profiles,
        ));
    }
    pub(super) fn terminal_recent_menu(&mut self, ctx: &egui::Context) {
        self.mark_popup_open(ctx);
        self.terminals.menu = Some((self.terminals.anchor, Menu::Recent));
    }

    pub(in crate::app) fn draw_terminal_menu(&mut self, ui: &mut Ui, root: Rect) {
        if let Some((id, text, focus)) = &mut self.terminals.rename {
            let r = Rect::from_min_size(
                Pos2::new(root.center().x - 180., root.top() + 48.),
                Vec2::new(360., 70.),
            );
            controls::popup(ui.painter(), r);
            ui.painter().text(
                r.min + Vec2::new(12., 7.),
                Align2::LEFT_TOP,
                "Rename Terminal",
                font(13.),
                FG(),
            );
            let field =
                Rect::from_min_max(r.min + Vec2::new(10., 31.), r.max - Vec2::new(10., 10.));
            let key = egui::Id::unique("rename-terminal");
            controls::search_field(
                ui,
                field,
                text,
                key,
                "Terminal name",
                6.,
                std::mem::take(focus),
                "",
            );
            let save = ui.input(|i| i.key_pressed(Key::Enter));
            if save && let Some(session) = self.terminals.sessions.iter_mut().find(|s| s.id == *id)
            {
                let label = text.trim().to_owned();
                session.renamed = (!label.is_empty()).then_some(label);
            }
            if save
                || ui.input(|i| i.key_pressed(Key::Escape))
                || ui.input(|i| i.pointer.any_pressed()) && !ui.rect_contains_pointer(r)
            {
                self.terminals.rename = None;
                ui.memory_mut(|m| m.surrender_focus(key));
            }
        }
        let Some((pos, menu)) = self.terminals.menu.as_ref() else {
            return;
        };
        let current = self.terminals.sessions.get(self.active_terminal);
        let mut entries: Vec<(String, String, &str, bool)> = Vec::new();
        match menu {
            Menu::Join => {
                if let Some(active) = current {
                    for (i, s) in self
                        .terminals
                        .sessions
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| s.group != active.group)
                    {
                        entries.push((
                            format!("{}: {}", i + 1, s.label()),
                            s.id.to_string(),
                            "",
                            true,
                        ));
                    }
                }
            }
            Menu::Profiles => {
                for profile in available_terminal_profiles() {
                    entries.push((terminal_shell_name(&profile), profile, "", true));
                }
            }
            Menu::Paste(_, text) => {
                entries.push((
                    format!("Paste {} Lines", text.lines().count()),
                    "paste".into(),
                    "",
                    true,
                ));
                entries.push(("Paste as One Line".into(), "single".into(), "", true));
                entries.push(("Cancel".into(), "cancel".into(), "Escape", true));
            }
            Menu::Recent => {
                if let Some(s) = current {
                    for (i, text) in s.stream.recent.iter().rev().take(40).enumerate() {
                        entries.push((text.chars().take(85).collect(), i.to_string(), "", true));
                    }
                }
                if entries.is_empty() {
                    entries.push(("No recent commands".into(), "none".into(), "", false));
                }
            }
            Menu::Terminal => {
                let has_selection = current
                    .and_then(|s| s.term.selection_to_string())
                    .is_some_and(|s| !s.is_empty());
                entries.extend(
                    [
                        ("Split Terminal", "split", "Ctrl+Shift+5", true),
                        (
                            "Unsplit Terminal",
                            "unsplit",
                            "",
                            self.terminals.split_active(self.active_terminal),
                        ),
                        (
                            "Join Terminals…",
                            "join",
                            "",
                            self.terminals.members(self.active_terminal).len()
                                < self.terminals.count(),
                        ),
                        ("Kill Terminal", "kill", "", true),
                        ("", "sep", "", true),
                        ("Copy", "copy", "Ctrl+Shift+C", has_selection),
                        ("Paste", "paste", "Ctrl+Shift+V", true),
                        ("Select All", "select", "Ctrl+Shift+A", true),
                        ("", "sep", "", true),
                        ("Find", "find", "Ctrl+F", true),
                        ("Run Recent Command…", "recent", "Ctrl+Alt+R", true),
                        ("Clear", "clear", "", true),
                        ("Rename…", "rename", "", true),
                        ("Relaunch Active Terminal", "restart", "", true),
                    ]
                    .map(|(title, key, shortcut, enabled)| {
                        (title.into(), key.into(), shortcut, enabled)
                    }),
                );
            }
        }
        let items = entries
            .iter()
            .map(|(label, action, shortcut, enabled)| {
                (label.as_str(), action.as_str(), *shortcut, *enabled)
            })
            .collect::<Vec<_>>();
        let Some(action) = controls::context_menu(
            ui,
            root,
            *pos,
            "terminal-menu",
            &items,
            self.popup_opening_this_frame(ui.ctx()),
        ) else {
            return;
        };
        let Some((_, menu)) = self.terminals.menu.take() else {
            return;
        };
        if action.is_empty() {
            return;
        }
        match menu {
            Menu::Join => {
                if let Ok(id) = action.parse() {
                    self.join_terminal(id);
                }
            }
            Menu::Profiles => self.create_terminal_with_shell(action.to_owned()),
            Menu::Paste(id, text) => match action {
                "paste" => self.send_confirmed_paste(id, &text),
                "single" => {
                    self.send_confirmed_paste(id, &text.lines().collect::<Vec<_>>().join(" "))
                }
                _ => {}
            },
            Menu::Recent => {
                if let Some(s) = current
                    && let Some(command) = action
                        .parse::<usize>()
                        .ok()
                        .and_then(|i| s.stream.recent.iter().rev().nth(i))
                        .cloned()
                {
                    self.terminal_write_line(&command);
                }
            }
            Menu::Terminal => match action {
                "split" => self.split_terminal(),
                "kill" => self.kill_active_terminal(),
                "unsplit" => self.arrange_terminal(ui.ctx(), "terminal-unsplit"),
                "join" => self.arrange_terminal(ui.ctx(), "terminal-join"),
                "copy" => {
                    self.copy_terminal_selection(ui.ctx());
                }
                "select" => {
                    if let Some(s) = self.terminals.sessions.get_mut(self.active_terminal) {
                        s.select_all();
                    }
                }
                "paste" => self.paste_from_clipboard(ui.ctx()),
                "find" => self.begin_terminal_find(ui.ctx()),
                "recent" => self.terminal_recent_menu(ui.ctx()),
                "restart" => self.restart_terminal(),
                "clear" => self.clear_terminal(),
                "rename" => {
                    if let Some(s) = current {
                        self.terminals.rename = Some((s.id, s.label(), true));
                    }
                }
                _ => {}
            },
        }
        ui.ctx().request_repaint();
    }
}
