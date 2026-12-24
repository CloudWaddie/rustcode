use super::*;

#[derive(Clone)]
pub(super) enum Action {
    Tab(usize),
    Severity(usize),
    ActiveOnly,
    Excluded,
    Channel(String),
    Styled,
    Profile(String),
    Command(&'static str),
    Find,
    Kill,
    Copy,
    New,
    Sep,
}
type Entry = (String, Action, &'static str);
pub(super) type Popup = Vec<Entry>;

fn checked(title: &str, check: bool) -> String {
    if check {
        format!("✓ {title}")
    } else {
        title.into()
    }
}

/// At narrow widths the active view displaces less important tabs. Leave
/// space for the overflow button even when the active label won't fit.
fn visible_tabs<const N: usize>(widths: [f32; N], selected: usize, room: f32) -> [bool; N] {
    if widths.iter().sum::<f32>() <= room {
        return [true; N];
    }
    let mut visible = [false; N];
    let mut left = room - 30.;
    for index in std::iter::once(selected).chain((0..N).filter(|i| *i != selected)) {
        if widths[index] > left {
            break;
        }
        visible[index] = true;
        left -= widths[index];
    }
    visible
}

impl VSCodeClone {
    fn open_panel_menu(&mut self, ui: &Ui, anchor: Pos2, items: Popup) {
        self.mark_popup_open(ui.ctx());
        self.panel.popup = Some((anchor, items));
        ui.memory_mut(|m| m.stop_text_input());
    }
    pub(in crate::app) fn draw_panel_menu(&mut self, ui: &mut Ui, root: Rect) {
        let Some((pos, entries)) = &self.panel.popup else {
            return;
        };
        let items: Vec<_> = entries
            .iter()
            .map(|(name, a, keys)| {
                (
                    name.as_str(),
                    if matches!(a, Action::Sep) {
                        "sep"
                    } else {
                        name.as_str()
                    },
                    *keys,
                    true,
                )
            })
            .collect();
        let Some(id) = controls::context_menu(
            ui,
            root,
            *pos,
            "panel-popup",
            &items,
            self.popup_opening_this_frame(ui.ctx()),
        ) else {
            return;
        };
        let action = entries
            .iter()
            .find(|v| v.0 == id)
            .map(|item| item.1.clone());
        self.panel.popup = None;
        match action {
            Some(Action::Tab(index)) => self.focus_panel(ui.ctx(), index),
            Some(Action::ActiveOnly) => self.panel.problems.active_only ^= true,
            Some(Action::Excluded) => self.panel.problems.hide_excluded ^= true,
            Some(Action::Severity(k)) => self.panel.problems.hide[k] ^= true,
            Some(Action::Channel(name)) => self.panel.logs.set_channel(name),
            Some(Action::Styled) => self.panel.logs.wrap ^= true,
            Some(Action::Profile(shell)) => self.create_terminal_with_shell(shell),
            Some(Action::Command(command)) => self.run_command(ui, command),
            Some(Action::Find) => {
                if self.bottom_tab == 3 {
                    self.begin_terminal_find(ui.ctx());
                } else {
                    self.panel.request = Some(Target::Filter);
                }
            }
            Some(Action::Kill) => self.kill_active_terminal(),
            Some(Action::Copy) => self.copy_log(ui.ctx()),
            Some(Action::New) => self.create_terminal(),
            Some(Action::Sep) | None => {}
        }
        ui.ctx().request_repaint();
    }

    pub(super) fn draw_panel_header(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        count: usize,
        body: &mut Rect,
    ) {
        let p = ui.painter().clone();
        let bar = Rect::from_min_size(rect.min, Vec2::new(rect.width(), TAB_H));
        let top = CornerRadius {
            nw: 7,
            ne: 7,
            sw: 0,
            se: 0,
        };
        p.rect_filled(bar, top, PANEL_ALT());
        let y = bar.top() + 17.;
        let right = bar.right();
        let at = |x: f32| Pos2::new(right - x, y);
        if tool_button(
            ui,
            at(16.),
            icons::CLOSE,
            "Hide Panel (Ctrl+J)",
            false,
            true,
        ) {
            self.leave_panel(ui.ctx(), true);
            return;
        }
        if bar.width() > 110.
            && tool_button(
                ui,
                at(42.),
                if self.panel_maximized {
                    icons::SCREEN_NORMAL
                } else {
                    icons::SCREEN_FULL
                },
                if self.panel_maximized {
                    "Restore Panel Size"
                } else {
                    "Maximize Panel Size"
                },
                false,
                true,
            )
        {
            self.panel_maximized ^= true;
        }
        if bar.width() > 135. {
            p.line_segment(
                [at(58.) - Vec2::Y * 8., at(58.) + Vec2::Y * 8.],
                Stroke::new(1., INPUT_BORDER()),
            );
        }
        let tab = self.bottom_tab;
        let mut left = right - if bar.width() <= 110. { 32. } else { 64. };
        let tools = bar.width() > 155.;
        let mut filter = None;
        if tools {
            match tab {
                0 => {
                    let table = self.panel.problems.table;
                    if tool_button(
                        ui,
                        at(78.),
                        if table {
                            icons::LIST_TREE
                        } else {
                            icons::LIST_FLAT
                        },
                        if table {
                            "View as Tree"
                        } else {
                            "View as Table"
                        },
                        false,
                        true,
                    ) {
                        self.panel.problems.table = !table;
                        self.panel.problems.reset();
                    }
                    if !table
                        && tool_button(
                            ui,
                            at(104.),
                            icons::COLLAPSE_ALL,
                            "Collapse All",
                            false,
                            true,
                        )
                    {
                        self.panel.problems.collapse_all = true;
                    }
                    left = right - if table { 92. } else { 118. };
                }
                1 => left = self.output_tools(ui, bar),
                2 => {
                    if tool_button(ui, at(78.), icons::CLEAR_ALL, "Clear Console", false, true) {
                        self.panel.console.clear();
                    }
                    if tool_button(ui, at(104.), icons::SEARCH, "Find (Ctrl+F)", false, true) {
                        self.panel.request = Some(Target::Filter);
                    }
                    left = right - 116.;
                }
                3 => left = self.terminal_tools(ui, bar),
                5 => left = self.test_results_tools(ui, bar),
                _ => {
                    if tool_button(ui, at(78.), icons::REFRESH, "Refresh Ports", false, true) {
                        self.scan_listening_ports();
                    }
                    if tool_button(ui, at(104.), icons::ADD, "Add Local Port", false, true) {
                        self.panel.ports.adding = true;
                        self.panel.request = Some(Target::Port);
                    }
                    left = right - 116.;
                }
            }
            if tab <= 2 {
                let inline = bar.width() >= 640. && left - bar.left() >= 285.;
                if inline {
                    let wide = ui.memory(|m| m.has_focus(field_id(tab)))
                        || self.panel.request == Some(Target::Filter);
                    let w = if wide { 250. } else { 200. };
                    left -= w;
                    filter = Some(Rect::from_min_size(
                        Pos2::new(left, y - 12.),
                        Vec2::new(w, 24.),
                    ));
                } else if body.height() > 64. {
                    filter = Some(Rect::from_min_size(
                        body.min + Vec2::new(20., 10.),
                        Vec2::new(body.width() - 40., 24.),
                    ));
                    body.min.y += 44.;
                }
            }
        }
        if let Some(area) = filter {
            self.draw_panel_filter(ui, area);
        }
        let badge = if count == 0 {
            0.
        } else {
            text_width(&p, &count.to_string(), font(11.)).max(8.) + 15.
        };
        let order = [0, 1, 2, 3, 5, 4];
        let widths: [f32; 6] = std::array::from_fn(|n| {
            let i = order[n];
            if i == 5 && !self.testing.show_tab && tab != 5 {
                return 0.;
            }
            text_width(&p, TABS[i], font(13.)).ceil() + 32. + if i == 0 { badge } else { 0. }
        });
        let mut x = bar.left() + 1.;
        let selected = order.iter().position(|i| *i == tab).unwrap_or(0);
        let show = visible_tabs(widths, selected, left - x - 33.);
        for (n, &i) in order.iter().enumerate() {
            if widths[n] == 0. || !show[n] {
                continue;
            }
            let r = Rect::from_min_size(
                Pos2::new(x, bar.top() + 1.),
                Vec2::new(widths[n], TAB_H - 1.),
            );
            let resp = ui.interact(r, ui.scope_id().with(("tab", i)), Sense::click());
            let active = i == tab;
            if active {
                p.rect_filled(r, top, BG());
            } else if resp.hovered() {
                p.rect_filled(r, top, HOVER());
            } else if (n + 1..6)
                .find(|&k| widths[k] > 0.)
                .is_some_and(|k| k != selected && show[k])
            {
                p.line_segment(
                    [
                        r.right_center() - Vec2::Y * 8.,
                        r.right_center() + Vec2::Y * 8.,
                    ],
                    Stroke::new(1., BORDER()),
                );
            }
            let text_color = if active {
                FG_BRIGHT()
            } else if resp.hovered() {
                FG()
            } else {
                FG_DIM()
            };
            p.text(
                r.left_center() + Vec2::new(16., -2.),
                Align2::LEFT_CENTER,
                TABS[i],
                font(13.),
                text_color,
            );
            if i == 0 && count > 0 {
                let b = Rect::from_center_size(
                    r.right_center() - Vec2::X * (14. + badge / 2.),
                    Vec2::new(badge - 5., 16.),
                );
                p.rect_filled(b, 8, ACTIVE());
                p.text(
                    b.center() - Vec2::Y,
                    Align2::CENTER_CENTER,
                    count.to_string(),
                    font(11.),
                    FG(),
                );
            }
            if resp.clicked() {
                self.focus_panel(ui.ctx(), i);
            }
            if !KEYS[i].is_empty() {
                resp.on_hover_text(format!("{} ({})", TABS[i], KEYS[i]));
            }
            x += widths[n];
        }
        if (0..6).any(|n| !show[n] && widths[n] > 0.)
            && x + 24. < left
            && tool_button(
                ui,
                Pos2::new(x + 14., y),
                icons::MORE_ACTIONS,
                "Additional Views",
                false,
                true,
            )
        {
            let menu = (0..6)
                .filter(|&i| !show[i] && widths[i] > 0.)
                .map(|i| order[i])
                .map(|i| (checked(TABS[i], i == tab), Action::Tab(i), ""))
                .collect();
            self.open_panel_menu(ui, Pos2::new(x, bar.bottom()), menu);
        }
    }

    fn draw_panel_filter(&mut self, ui: &mut Ui, r: Rect) {
        let tab = self.bottom_tab;
        let id = field_id(tab);
        let hint = if tab == 0 {
            "Filter (e.g. text, **/*.ts, !**/node_modules/**)"
        } else {
            r"Filter (e.g. text, !exclude, \escape)"
        };
        let focus = self.panel.request == Some(Target::Filter);
        if controls::search_field(
            ui,
            r,
            &mut self.panel.filters[tab],
            id,
            hint,
            if tab == 0 { 24. } else { 5. },
            focus,
            "",
        ) {
            filter_changed(&mut self.panel, tab);
        }
        if ui.memory(|m| m.has_focus(id)) {
            self.panel.focused = true;
            self.explorer.focused = false;
        }
        if tab == 0 {
            let tree = &self.panel.problems;
            let active = tree.hide.contains(&true) || tree.active_only || tree.hide_excluded;
            let at = r.right_center() - Vec2::X * 12.;
            if tool_button(ui, at, icons::FILTER, "More Filters", active, true) {
                let mut menu: Popup = ["Show Errors", "Show Warnings", "Show Infos"]
                    .iter()
                    .enumerate()
                    .map(|(i, t)| (checked(t, !tree.hide[i]), Action::Severity(i), ""))
                    .collect();
                menu.extend([
                    ("".into(), Action::Sep, ""),
                    (
                        checked("Show Active File Only", tree.active_only),
                        Action::ActiveOnly,
                        "",
                    ),
                    (
                        checked("Show Excluded Files", !tree.hide_excluded),
                        Action::Excluded,
                        "",
                    ),
                ]);
                self.open_panel_menu(ui, at + Vec2::new(-10., 10.), menu);
            }
        }
    }
}
impl VSCodeClone {
    fn output_tools(&mut self, ui: &mut Ui, bar: Rect) -> f32 {
        let y = bar.top() + 17.;
        let right = bar.right();
        let at = |x: f32| Pos2::new(right - x, y);
        if tool_button(
            ui,
            at(78.),
            icons::MORE_ACTIONS,
            "More Actions",
            false,
            true,
        ) {
            let items = vec![
                ("Find".into(), Action::Find, "Ctrl+F"),
                ("Copy All".into(), Action::Copy, ""),
                (
                    checked("Word Wrap", self.panel.logs.wrap),
                    Action::Styled,
                    "",
                ),
            ];
            self.open_panel_menu(ui, at(90.) + Vec2::Y * 12., items);
        }
        let locked = self.panel.logs.locked;
        if tool_button(
            ui,
            at(104.),
            if locked { icons::UNLOCK } else { icons::LOCK },
            if locked {
                "Turn Auto Scrolling On"
            } else {
                "Turn Auto Scrolling Off"
            },
            false,
            true,
        ) {
            self.panel.logs.locked = !locked;
        }
        if bar.width() < 205. {
            return right - 118.;
        }
        if tool_button(ui, at(130.), icons::CLEAR_ALL, "Clear Output", false, true) {
            self.clear_log();
        }
        let width = 170.0f32.min(bar.width() - 205.);
        if width < 70. {
            return right - 144.;
        }
        let r = Rect::from_center_size(at(144. + width / 2.), Vec2::new(width, 22.));
        let p = ui.painter().clone();
        p.rect_filled(r, 4, BG());
        p.rect_stroke(r, 4, Stroke::new(1., INPUT_BORDER()), StrokeKind::Inside);
        let channel = self.panel.logs.channel();
        label(
            &p,
            Rect::from_min_max(r.min + Vec2::new(8., -2.), r.max - Vec2::new(22., 2.)),
            channel,
            font(13.),
            FG(),
        );
        p.text(
            r.right_center() - Vec2::X * 12.,
            Align2::CENTER_CENTER,
            icons::CHEVRON_DOWN.to_string(),
            font(16.),
            FG(),
        );
        if ui
            .interact(r, ui.scope_id().with("channels"), Sense::click())
            .clicked()
        {
            let items = self
                .output_channels()
                .into_iter()
                .map(|name| (checked(&name, name == channel), Action::Channel(name), ""))
                .collect();
            self.open_panel_menu(ui, r.left_bottom(), items);
        }
        r.left() - 4.
    }

    fn terminal_tools(&mut self, ui: &mut Ui, r: Rect) -> f32 {
        let right = r.right();
        let at = |x: f32| Pos2::new(right - x, r.top() + 17.);
        let single = self.terminals.count() <= 1 && r.width() >= 250.;
        if tool_button(
            ui,
            at(78.),
            icons::MORE_ACTIONS,
            "More Actions",
            false,
            true,
        ) {
            self.open_panel_menu(
                ui,
                at(90.) + Vec2::Y * 12.,
                vec![
                    ("New Terminal".into(), Action::New, "Ctrl+Shift+\u{60}"),
                    (
                        "Split Terminal".into(),
                        Action::Command("terminal-split"),
                        "Ctrl+Shift+5",
                    ),
                    ("Kill Terminal".into(), Action::Kill, ""),
                    ("".into(), Action::Sep, ""),
                    ("Find".into(), Action::Find, "Ctrl+F"),
                    (
                        "Clear Terminal".into(),
                        Action::Command("terminal-clear"),
                        "",
                    ),
                    (
                        "Relaunch Active Terminal".into(),
                        Action::Command("terminal-restart"),
                        "",
                    ),
                ],
            );
        }
        if single {
            if tool_button(ui, at(104.), icons::TRASH, "Kill Terminal", false, true) {
                self.kill_active_terminal();
            }
            if tool_button(
                ui,
                at(130.),
                icons::SPLIT_HORIZONTAL,
                "Split Terminal (Ctrl+Shift+5)",
                false,
                true,
            ) {
                self.split_terminal();
            }
        }
        let x = if single { 153. } else { 100. };
        let menu = Rect::from_center_size(at(x), Vec2::new(15., 21.));
        let resp = ui
            .interact(menu, ui.scope_id().with("profile"), Sense::click())
            .on_hover_text("Launch Profile…");
        if resp.hovered() {
            ui.painter().rect_filled(menu, 3, HOVER());
        }
        ui.painter().text(
            menu.center(),
            Align2::CENTER_CENTER,
            icons::CHEVRON_DOWN.to_string(),
            font(13.),
            FG(),
        );
        if resp.clicked() {
            let profiles = available_terminal_profiles()
                .into_iter()
                .map(|shell| (terminal_shell_name(&shell), Action::Profile(shell), ""))
                .collect();
            self.open_panel_menu(ui, menu.left_bottom(), profiles);
        }
        if tool_button(
            ui,
            at(x + 18.),
            icons::ADD,
            "New Terminal (Ctrl+Shift+\u{60})",
            false,
            true,
        ) {
            self.create_terminal();
        }
        if single && r.width() >= 290. {
            let (shell, cwd) = self.terminal_title();
            let p = ui.painter().clone();
            let w = (text_width(&p, &shell, font(11.)) + 27.).min(145.);
            let button = Rect::from_center_size(at(x + 31. + w / 2.), Vec2::new(w, 21.));
            let resp = ui
                .interact(button, ui.scope_id().with("active-shell"), Sense::click())
                .on_hover_text(cwd.display().to_string());
            if resp.clicked() {
                self.focus_panel(ui.ctx(), 3);
            }
            if resp.hovered() {
                p.rect_filled(button, 4, HOVER());
            }
            p.text(
                button.left_center() + Vec2::X * 10.,
                Align2::CENTER_CENTER,
                if self.task_terminal() {
                    '\u{eb6d}'
                } else {
                    icons::TERMINAL
                }
                .to_string(),
                font(16.),
                FG(),
            );
            label(
                &p,
                Rect::from_min_max(button.min + Vec2::new(21., -1.), button.max - Vec2::Y),
                &shell,
                font(11.),
                FG(),
            );
            return button.left();
        }
        right - x - 32.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn active_and_overflow_tabs_share_the_available_space() {
        let widths = [93., 77., 131., 86., 63.];
        assert_eq!(
            visible_tabs(widths, 0, 436.),
            [true, true, true, true, false]
        );
        assert_eq!(
            visible_tabs(widths, 1, 235.),
            [true, true, false, false, false]
        );
        assert_eq!(
            visible_tabs(widths, 2, 194.),
            [false, false, true, false, false]
        );
        assert_eq!(visible_tabs(widths, 2, 145.), [false; 5]);
        for active in 0..5 {
            for w in 30..500 {
                let tabs = visible_tabs(widths, active, w as f32);
                let used = widths
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| tabs[*i])
                    .map(|(_, w)| w)
                    .sum::<f32>()
                    + if tabs.contains(&false) { 30. } else { 0. };
                assert!(used <= w as f32);
                if !tabs[active] {
                    assert!(tabs == [false; 5]);
                }
            }
        }
    }
}
