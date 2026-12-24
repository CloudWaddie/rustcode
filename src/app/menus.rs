//! Desktop menubar, its overflow and the Manage button. Mouse and keyboard
//! share a stack of menus. Keep the active row and scroll per level so that
//! returning from a submenu leaves its parent in the same position.
use super::*;
use controls::{label, popup, scrollbar, text_width};
use std::time::{Duration, Instant};

mod actions;
mod catalog;
const ROW: f32 = 24.;
const SEPARATOR: f32 = 11.;
const PAD: f32 = 5.;
const HOVER_DELAY: Duration = Duration::from_millis(160);

#[derive(Clone)]
enum Action {
    Command(&'static str),
    Branch(&'static str),
    Recent(PathBuf),
    Setting(&'static str, &'static str),
    Link(&'static str),
    Separator,
}

#[derive(Clone)]
struct Item {
    title: String,
    hot: Option<char>,
    action: Action,
    keys: String,
    enabled: bool,
    checked: bool,
}

impl Item {
    fn new(title: &str, action: Action, keys: &str) -> Self {
        let hot = title
            .split_once('&')
            .and_then(|(_, s)| s.chars().next())
            .map(|c| c.to_ascii_lowercase());
        Self {
            title: title.replacen('&', "", 1),
            hot,
            keys: keys.into(),
            action,
            enabled: true,
            checked: false,
        }
    }
    fn when(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    fn check(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
    fn height(&self) -> f32 {
        if matches!(self.action, Action::Separator) {
            SEPARATOR
        } else {
            ROW
        }
    }
}

#[derive(Default)]
struct Level {
    name: &'static str,
    selected: Option<usize>,
    pending: Option<(usize, Instant)>,
    scroll: f32,
    seek: bool,
    auto_select: bool,
}
impl Level {
    fn new(name: &'static str, keyboard: bool) -> Self {
        Self {
            name,
            auto_select: keyboard,
            ..Default::default()
        }
    }
    fn step(&mut self, items: &[Item], forward: bool, edge: bool) {
        let start = match (self.selected, edge, forward) {
            (Some(i), false, _) => i,
            (_, _, true) => items.len().saturating_sub(1),
            _ => 0,
        };
        self.selected = (1..=items.len())
            .map(|n| {
                if forward {
                    (start + n) % items.len()
                } else {
                    (start + items.len() - n) % items.len()
                }
            })
            .find(|&i| items[i].enabled);
        self.auto_select = false;
        self.seek = true;
        self.pending = None;
    }
}

#[derive(Default)]
pub(super) struct State {
    stack: Vec<Level>,
    keyboard: bool,
    keys: Vec<Key>,
    restore_editor: bool,
    last_pointer: Option<Pos2>,
}

fn mnemonic(key: Key) -> Option<&'static str> {
    Some(match key {
        Key::F => "File",
        Key::E => "Edit",
        Key::S => "Selection",
        Key::V => "View",
        Key::G => "Go",
        Key::R => "Run",
        Key::T => "Terminal",
        Key::H => "Help",
        _ => return None,
    })
}

fn navigate_header(name: &'static str, forward: bool) -> &'static str {
    let order = titlebar::MENUS;
    let index = order
        .iter()
        .position(|n| *n == name)
        .unwrap_or(order.len() - 1);
    order[if forward {
        (index + 1) % order.len()
    } else {
        (index + order.len() - 1) % order.len()
    }]
}

fn bounds(
    root: Rect,
    width: f32,
    height: f32,
    anchor: Pos2,
    parent: Option<Rect>,
    gear: bool,
) -> Rect {
    let width = width.min((root.width() - 12.).max(1.));
    let top = root.top() + if gear { 6. } else { TITLE_H - 6. };
    let height = height.min((root.bottom() - top - 6.).max(1.));
    let mut pos = anchor;
    if let Some(p) = parent {
        pos.x = if p.right() + width > root.right() - 6. {
            p.left() - width + 1.
        } else {
            p.right() - 1.
        };
    }
    pos.x = pos.x.min(root.right() - width - 6.).max(root.left() + 6.);
    pos.y = pos.y.min(root.bottom() - height - 6.).max(top);
    Rect::from_min_size(pos.round(), Vec2::new(width, height))
}

impl VSCodeClone {
    pub(super) fn begin_menu(&mut self, ctx: &egui::Context, name: &'static str, keyboard: bool) {
        let restore = self.editor_focused || self.menus.restore_editor;
        self.open_menu = Some(name);
        self.menus = State {
            stack: vec![Level::new(name, keyboard)],
            keyboard,
            restore_editor: restore,
            last_pointer: ctx.input(|i| i.pointer.hover_pos()),
            ..Default::default()
        };
        self.completion_open = false;
        self.mark_popup_open(ctx);
    }

    fn close_menu(&mut self, restore: bool) {
        self.open_menu = None;
        if restore && self.menus.restore_editor {
            self.editor_focus_request = true;
        }
        self.menus = State::default();
    }

    pub(super) fn menu_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.command_palette
            || self.trust_dialog_open
            || self.confirm_close.is_some()
            || self.editor_context_menu.is_some()
            || self.tab_menu.is_some()
            || self.breadcrumb_file_menu.is_some()
        {
            return false;
        }
        let events = ctx.input(|i| i.events.clone());
        for event in events {
            let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } = event
            else {
                continue;
            };
            if controls::is_modifier(key) {
                continue;
            }
            if modifiers.alt
                && !modifiers.ctrl
                && !modifiers.shift
                && !modifiers.mac_cmd
                && let Some(name) = mnemonic(key)
            {
                self.begin_menu(ctx, name, true);
            } else if self.open_menu.is_some() {
                self.menus.keys.push(key);
            }
        }
        if self.open_menu.is_none() {
            return false;
        }
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                !matches!(
                    e,
                    egui::Event::Key { .. }
                        | egui::Event::Text(_)
                        | egui::Event::Copy
                        | egui::Event::Cut
                        | egui::Event::Paste(_)
                )
            })
        });
        true
    }

    fn menu_navigation(&mut self, ui: &Ui, root: &mut &'static str) -> Option<Action> {
        for key in std::mem::take(&mut self.menus.keys) {
            let name = self.menus.stack.last()?.name;
            let items = self.menu_items(name, ui);
            let level = self.menus.stack.last_mut()?;
            if level.auto_select {
                level.step(&items, true, true);
            }
            self.menus.keyboard = true;
            level.pending = None;
            match key {
                Key::Escape | Key::ArrowLeft if self.menus.stack.len() > 1 => {
                    self.menus.stack.pop();
                }
                Key::Escape | Key::Tab => {
                    self.close_menu(true);
                    return None;
                }
                Key::ArrowUp | Key::ArrowDown | Key::Home | Key::End => {
                    let level = self.menus.stack.last_mut()?;
                    level.step(
                        &items,
                        matches!(key, Key::ArrowDown | Key::Home),
                        matches!(key, Key::Home | Key::End),
                    );
                }
                _ => {
                    let index = if matches!(
                        key,
                        Key::Enter | Key::Space | Key::ArrowRight | Key::ArrowLeft
                    ) {
                        self.menus.stack.last()?.selected
                    } else {
                        let hot = key
                            .name()
                            .chars()
                            .next()
                            .filter(|_| key.name().len() == 1)
                            .map(|c| c.to_ascii_lowercase());
                        let Some(hot) = hot else { continue };
                        let pos = items
                            .iter()
                            .position(|row| row.enabled && row.hot == Some(hot))
                            .or_else(|| {
                                items.iter().position(|row| {
                                    row.enabled && row.title.to_ascii_lowercase().starts_with(hot)
                                })
                            });
                        let Some(pos) = pos else { continue };
                        self.menus.stack.last_mut()?.selected = Some(pos);
                        Some(pos)
                    };
                    let action = index
                        .and_then(|i| items.get(i))
                        .filter(|item| item.enabled)
                        .map(|item| item.action.clone());
                    if key != Key::ArrowLeft
                        && let Some(Action::Branch(next)) = action
                    {
                        self.menus.stack.push(Level::new(next, true));
                    } else if matches!(key, Key::ArrowLeft | Key::ArrowRight) && *root != "gear" {
                        *root = navigate_header(*root, key == Key::ArrowRight);
                        self.open_menu = Some(*root);
                        self.menus.stack = vec![Level::new(*root, true)];
                        ui.ctx().request_repaint();
                    } else if !matches!(key, Key::ArrowLeft | Key::ArrowRight) && action.is_some() {
                        return action;
                    }
                }
            }
        }
        None
    }
    pub(super) fn draw_menu_overlay(&mut self, ui: &mut Ui, root: Rect) {
        let Some(mut name) = self.open_menu else {
            self.menus = State::default();
            return;
        };
        if self.menus.stack.first().map(|l| l.name) != Some(name) {
            self.begin_menu(ui.ctx(), name, false);
        }
        if let Some(action) = self.menu_navigation(ui, &mut name) {
            self.close_menu(true);
            self.menu_action(ui, action);
            return;
        }
        if self.open_menu.is_none() {
            return;
        }
        let gear = name == "gear";
        let active_id = ui.scope_id().with("menubar-popup");
        let underlay = Rect::from_min_max(root.min + Vec2::Y * TITLE_H, root.max);
        ui.interact(
            underlay,
            active_id.with("backdrop"),
            Sense::click_and_drag(),
        );
        let pointer = ui.input(|i| i.pointer.hover_pos());
        if pointer != self.menus.last_pointer && pointer.is_some() {
            self.menus.keyboard = false;
            self.menus.last_pointer = pointer;
        }
        let now = Instant::now();
        let mut anchor = Pos2::new(self.menu_anchor, root.top() + TITLE_H - 6.);
        let mut parent = None;
        let mut inside = false;
        let mut depth = 0;
        let mut chosen = None;
        while depth < self.menus.stack.len() && depth < 6 {
            let name = self.menus.stack[depth].name;
            let items = self.menu_items(name, ui);
            let id = active_id.with((name, depth));
            let p = ui.painter().clone();
            let mut width = if name == "..." && self.visible_menu_count == 0 {
                248.
            } else {
                catalog::width(name)
            };
            let mut ys = Vec::new();
            let mut height = 0.;
            for item in &items {
                ys.push(height);
                height += item.height();
                let text = text_width(&p, &item.title, font(13.));
                let key = text_width(&p, &item.keys, font(13.));
                width = width.max((text + key + 68.).ceil().min(640.));
            }
            if gear && depth == 0 {
                anchor.x = if self.str_setting("workbench.sideBar.location", "left") == "right" {
                    root.right() - 44. - width
                } else {
                    root.left() + 44.
                };
                anchor.y = root.bottom() - 36. - height - 2. * PAD;
            }
            let menu = bounds(root, width, height + 2. * PAD, anchor, parent, gear);
            let port = menu.shrink(PAD);
            let over = pointer.is_some_and(|pos| menu.contains(pos));
            inside |= over;
            let keyboard = self.menus.keyboard;
            let level = &mut self.menus.stack[depth];
            if level.auto_select {
                level.step(&items, true, true);
            }
            if over && ui.input(|i| i.smooth_scroll_delta.y != 0.) {
                level.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
                level.pending = None;
                level.selected = None;
            }
            if level.seek
                && let Some(y) = level.selected.and_then(|i| ys.get(i))
            {
                level.scroll = level.scroll.min(*y).max(*y + ROW - port.height());
                level.seek = false;
            }
            level.scroll = level.scroll.clamp(0., (height - port.height()).max(0.));
            popup(&p, menu);
            let p = p.with_clip_rect(port.expand2(Vec2::X * 4.).intersect(ui.clip_rect()));
            let mut hover = None;
            for (i, item) in items.iter().enumerate() {
                let row = Rect::from_min_size(
                    port.min + Vec2::Y * (ys[i] - level.scroll.round()),
                    Vec2::new(port.width(), item.height()),
                );
                if !row.intersects(port) {
                    continue;
                }
                if matches!(item.action, Action::Separator) {
                    hline(
                        &p,
                        Rect::from_min_max(menu.min, menu.max),
                        row.center().y,
                        BORDER(),
                    );
                    continue;
                }
                let hit = ui.interact(row.intersect(port), id.with(i), Sense::click());
                if over && pointer.is_some_and(|pos| row.contains(pos)) && !keyboard {
                    hover = Some(i);
                }
                if item.enabled && hit.clicked() {
                    chosen = Some(item.action.clone());
                }
                let focused = level.selected == Some(i) && item.enabled;
                let fg = if item.enabled { FG() } else { FG_DISABLED() };
                if focused {
                    p.rect_filled(row, 6, ACTIVE());
                    p.rect_stroke(row, 6, Stroke::new(1., ACCENT()), StrokeKind::Inside);
                }
                if item.checked {
                    p.text(
                        row.left_center() + Vec2::new(13., 0.),
                        Align2::CENTER_CENTER,
                        icons::CHECK.to_string(),
                        font(14.),
                        fg,
                    );
                }
                let title = Rect::from_min_max(
                    row.min + Vec2::new(26., -1.),
                    row.max - Vec2::new(30. + text_width(&p, &item.keys, font(13.)), 1.),
                );
                label(&p, title, &item.title, font(13.), fg);
                if keyboard
                    && let Some(hot) = item.hot
                    && let Some(pos) = item.title.to_ascii_lowercase().find(hot)
                {
                    let a = title.left() + text_width(&p, &item.title[..pos], font(13.));
                    let b = title.left() + text_width(&p, &item.title[..pos + 1], font(13.));
                    p.line_segment(
                        [
                            Pos2::new(a, title.center().y + 7.5),
                            Pos2::new(b, title.center().y + 7.5),
                        ],
                        Stroke::new(1., fg),
                    );
                }
                if matches!(item.action, Action::Branch(_)) {
                    p.text(
                        row.right_center() - Vec2::new(16., 0.),
                        Align2::CENTER_CENTER,
                        icons::CHEVRON_RIGHT.to_string(),
                        font(13.),
                        if item.enabled { FG_DIM() } else { fg },
                    );
                } else if !item.keys.is_empty() {
                    p.text(
                        row.right_center() - Vec2::new(26., 1.),
                        Align2::RIGHT_CENTER,
                        &item.keys,
                        font(13.),
                        if item.enabled { FG_DIM() } else { fg },
                    );
                }
            }
            let offset = level.scroll;
            scrollbar(ui, id.with("scroll"), port, height, &mut level.scroll);
            let scrolled = offset != level.scroll;
            let has_sub = self.menus.stack.len() > depth + 1;
            let level = &mut self.menus.stack[depth];
            let mut child = None;
            let mut collapse = scrolled;
            if let Some(i) = hover {
                let clicked = chosen.is_some();
                if (!has_sub && level.selected != Some(i)) || clicked {
                    level.selected = Some(i);
                    ui.ctx().request_repaint();
                }
                if level.pending.is_none_or(|(row, _)| row != i) {
                    level.pending = Some((i, now));
                }
                let elapsed = now.duration_since(level.pending.unwrap().1);
                if clicked || elapsed >= HOVER_DELAY {
                    level.selected = Some(i);
                    child = match items[i].action {
                        Action::Branch(next) if items[i].enabled => Some(next),
                        _ => None,
                    };
                    collapse = child.is_none();
                    if child.is_some() {
                        chosen = None;
                    }
                } else {
                    ui.ctx().request_repaint_after(HOVER_DELAY - elapsed);
                }
            } else {
                level.pending = None;
            }
            let Some(y) = level.selected.and_then(|i| ys.get(i)) else {
                self.menus.stack.truncate(depth + 1);
                break;
            };
            let offset = level.scroll;
            if collapse {
                self.menus.stack.truncate(depth + 1);
            } else if let Some(next) = child
                && self
                    .menus
                    .stack
                    .get(depth + 1)
                    .is_none_or(|l| l.name != next)
            {
                self.menus.stack.truncate(depth + 1);
                self.menus.stack.push(Level::new(next, false));
                ui.ctx().request_repaint();
            }
            anchor = Pos2::new(menu.right() - 1., port.top() + *y - offset.round() - 4.);
            parent = Some(menu);
            depth += 1;
        }
        if let Some(action) = chosen {
            self.close_menu(true);
            self.menu_action(ui, action);
        } else if !self.popup_opening_this_frame(ui.ctx())
            && !inside
            && ui.input(|i| {
                (i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|pos| pos.y >= root.top() + TITLE_H))
                    || !i.viewport().focused.unwrap_or(true)
            })
        {
            self.close_menu(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arrows_skip_disabled_items_and_separators_and_wrap_around() {
        let mut level = Level::default();
        let items = [
            Item::new("Unavailable", Action::Command(""), "").when(false),
            Item::new("Action", Action::Command(""), ""),
            Item::new("", Action::Separator, "").when(false),
            Item::new("Last", Action::Command(""), ""),
        ];
        for (forward, edge, expected) in [
            (true, true, 1),
            (true, false, 3),
            (true, false, 1),
            (false, false, 3),
            (false, true, 3),
        ] {
            level.step(&items, forward, edge);
            assert_eq!(level.selected, Some(expected));
        }
        level.step(&[], true, true);
        assert_eq!(level.selected, None);
    }
    #[test]
    fn flyouts_flip_and_fit_the_smallest_window() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 520.));
        let parent = Rect::from_min_size(Pos2::new(430., 30.), Vec2::new(340., 470.));
        let popup = bounds(screen, 360., 612., parent.max, Some(parent), false);
        assert!(screen.contains_rect(popup));
        assert_eq!(popup.right(), parent.left() + 1.);
        assert_eq!(popup.top(), TITLE_H - 6.);
    }
}
