//! Settings and Keyboard Shortcuts share a modal editor. Opening the same
//! content in a tab keeps the current scope, filter, and scroll position.
use super::*;
use controls::{label, search_field, text_width, tool_button};
use serde_json::{Value, json};

mod catalog;
mod view;
mod widgets;

#[derive(Copy, Clone, PartialEq)]
enum Pane {
    Settings,
    Keys,
    Trust,
}

#[derive(Clone, Copy)]
enum Menu {
    Filters,
    Setting(&'static str),
    Options(&'static str),
    Sync,
}
struct Popup {
    menu: Menu,
    origin: Pos2,
    opening: bool,
}

#[derive(Default)]
pub(super) struct State {
    pane: Option<Pane>,
    expanded: bool,
    restore_editor: bool,
    pub(super) focus: bool,
    focus_control: bool,
    pub(super) query: String,
    previous: String,
    history: Vec<String>,
    history_index: Option<usize>,
    category: Option<&'static str>,
    subgroup: Option<&'static str>,
    expanded_groups: HashSet<&'static str>,
    scroll: f32,
    tree_scroll: f32,
    menu: Option<Popup>,
    drafts: HashMap<String, String>,
    error: String,
    chord: Option<std::time::Instant>,
    dismiss: bool,
}

impl State {
    pub fn is_open(&self) -> bool {
        self.pane.is_some()
    }
    fn show(&mut self, menu: Menu, origin: Pos2) {
        self.menu = Some(Popup {
            menu,
            origin,
            opening: true,
        });
    }
    fn remember(&mut self) {
        if self.query.is_empty() {
            return;
        }
        self.history.retain(|v| v != &self.query);
        self.history.insert(0, self.query.clone());
        self.history.truncate(30);
        self.history_index = None;
    }
    fn filter_changed(&mut self) {
        self.previous = self.query.clone();
        self.scroll = 0.;
        self.tree_scroll = 0.;
        self.category = None;
        self.subgroup = None;
        self.error.clear();
    }
    fn language(&self) -> Option<&str> {
        self.query
            .split_whitespace()
            .find_map(|q| q.strip_prefix("@lang:"))
            .filter(|id| {
                !id.is_empty()
                    && id
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '+'))
            })
    }
}

fn modal_size(root: Rect, expanded: bool) -> Vec2 {
    if expanded {
        return root.size();
    }
    let w = (root.width() * 0.8)
        .min(1400.)
        .max(460.)
        .min((root.width() - 16.).max(1.));
    let h = ((root.height() - 60.) * 0.8)
        .max(300.)
        .min((root.height() - 16.).max(1.));
    Vec2::new(w.round(), h.round())
}

fn search_id() -> egui::Id {
    egui::Id::unique("settings-search-field")
}

impl VSCodeClone {
    pub(super) fn open_settings(&mut self) {
        self.open_preferences(Pane::Settings);
    }
    pub(super) fn settings_sync_menu(&mut self, root: Rect) {
        self.open_settings();
        self.settings
            .show(Menu::Sync, root.center() - Vec2::new(150., 38.));
    }
    pub(super) fn open_trust_editor(&mut self) {
        self.open_preferences(Pane::Trust);
    }
    pub(super) fn open_keybindings(&mut self) {
        self.open_preferences(Pane::Keys);
    }
    fn open_preferences(&mut self, pane: Pane) {
        self.open_menu = None;
        self.bindings.clear_popups();
        self.settings.focus = true;
        self.settings.dismiss = false;
        self.settings.menu = None;
        self.settings.error.clear();
        self.settings.drafts.clear();
        self.suggest.close();
        self.editor_focus_request = false;
        self.terminal_focused = false;
        if matches!(
            self.str_setting("workbench.editor.useModal", "some")
                .as_str(),
            "none" | "never" | "off"
        ) || self.tabs.iter().any(|t| match pane {
            Pane::Settings => t.settings_ui && !t.trust_ui,
            Pane::Trust => t.trust_ui,
            Pane::Keys => t.keybindings_ui,
        }) {
            self.settings.pane = None;
            match pane {
                Pane::Settings => self.dock_settings(),
                Pane::Keys => self.dock_keybindings(),
                Pane::Trust => self.dock_trust(),
            }
        } else {
            if self.settings.pane.is_none() {
                self.settings.restore_editor = self.editor_focused;
            }
            self.settings.pane = Some(pane);
        }
    }
    pub(super) fn close_preferences(&mut self) {
        self.settings.remember();
        self.settings.menu = None;
        self.settings.pane = None;
        self.settings.dismiss = false;
        self.settings.focus = false;
        self.settings.chord = None;
        self.bindings.clear_popups();
        self.editor_focus_request = self.settings.restore_editor;
    }

    pub(super) fn settings_keys(&mut self, ctx: &egui::Context) {
        if self.settings.pane == Some(Pane::Keys) && self.shortcut_editor_keys(ctx) {
            return;
        }
        let mods = controls::key_modifiers(ctx);
        let key = |k| ctx.input(|i| i.key_pressed(k));
        if self.settings.menu.is_some() {
            return;
        }
        if key(Key::Escape) || mods.command && key(Key::W) {
            self.settings.dismiss = true;
        } else if mods.command && key(Key::K) {
            self.settings.chord = Some(std::time::Instant::now());
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e, egui::Event::Key { key: Key::K, .. }))
            });
        } else if mods.command
            && key(Key::S)
            && self
                .settings
                .chord
                .take()
                .is_some_and(|t| t.elapsed().as_secs_f32() < 2.)
        {
            self.open_keybindings();
        } else if mods.command && key(Key::Comma) {
            self.open_settings();
        } else if mods.command && key(Key::F) {
            self.settings.focus = true;
        }
    }

    pub(super) fn draw_with_settings(&mut self, ui: &mut Ui, root: Rect) {
        for action in std::mem::take(&mut self.bindings.actions) {
            self.run_command(ui, action);
        }
        // Some native surfaces (terminal, drag handlers, keyboard navigation)
        // read raw events in addition to egui Responses. While a modal owns
        // the frame those events must reach only that modal.
        let has_menu = self.open_menu.is_some();
        if self.trust_dialog_open && !self.trust.terminal {
            self.trust_dialog_open = false;
            self.open_trust_editor();
        }
        if self.settings.is_open() || has_menu || self.trust_dialog_open || self.scm.modal() || self.scm.menu_open() {
            let input = ui.input_mut(|i| {
                let original = i.clone();
                i.events.clear();
                if !has_menu
                    || !i
                        .pointer
                        .hover_pos()
                        .is_some_and(|pos| pos.y < root.top() + TITLE_H)
                {
                    i.pointer = Default::default();
                }
                i.smooth_scroll_delta = Vec2::ZERO;
                i.modifiers = egui::Modifiers::NONE;
                original
            });
            self.draw_root(ui, root);
            ui.input_mut(|i| *i = input);
        } else {
            self.draw_root(ui, root);
        }
        if self.trust.terminal {
            self.draw_terminal_trust(ui, root);
            return;
        }
        if self.scm.modal() || self.scm.menu_open() {
            self.draw_scm_overlay(ui,root);
            return;
        }
        self.draw_menu_overlay(ui, root);
        if self.developer_tools {
            let ctx = ui.ctx().clone();
            egui::Window::new("Developer Tools")
                .open(&mut self.developer_tools)
                .default_width(390.)
                .vscroll(true)
                .show(&ctx, |ui| ctx.inspection_ui(ui));
        }
        let Some(pane) = self.settings.pane else {
            return;
        };
        let size = modal_size(root, self.settings.expanded);
        let id = egui::Id::unique("workbench-modal-editor");
        let modal = egui::Modal::new(id)
            .frame(Frame::NONE)
            .backdrop_color(Color32::from_black_alpha(128))
            .area(
                egui::Modal::default_area(id)
                    .fade_in(false)
                    .default_size(size),
            );
        let ctx = ui.ctx().clone();
        let popup_open = self.settings.menu.is_some() || self.bindings.busy();
        let mut dock = false;
        let mut show_json = false;
        let result = modal.show(&ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let p = ui.painter().clone();
            let radius = if self.settings.expanded { 0 } else { 8 };
            let top = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 34.));
            let body = Rect::from_min_max(top.left_bottom() + Vec2::X, rect.max - Vec2::splat(1.));
            let shadow = egui::epaint::Shadow {
                offset: [0, 4],
                blur: 18,
                spread: 0,
                color: Color32::from_black_alpha(55),
            };
            p.add(shadow.as_shape(rect, CornerRadius::same(radius)));
            p.rect_filled(rect, radius, EDITOR_BG());
            p.rect_filled(
                top,
                CornerRadius {
                    nw: radius,
                    ne: radius,
                    sw: 0,
                    se: 0,
                },
                BG(),
            );
            p.line_segment(
                [
                    top.left_bottom() - Vec2::Y * 0.5,
                    top.right_bottom() - Vec2::Y * 0.5,
                ],
                Stroke::new(1., BORDER()),
            );
            let (name, icon) = match pane {
                Pane::Settings => ("Settings", '\u{eb52}'),
                Pane::Keys => ("Keyboard Shortcuts", icons::KEYBOARD),
                Pane::Trust => ("Workspace Trust", icons::SHIELD),
            };
            p.text(
                top.left_center() + Vec2::X * 20.,
                Align2::CENTER_CENTER,
                icon.to_string(),
                font(12.),
                FG_DIM(),
            );
            label(
                &p,
                Rect::from_min_max(top.min + Vec2::X * 33., top.max - Vec2::X * 124.),
                name,
                bold(12.),
                FG_DIM(),
            );
            let right = top.right_center();
            let point = |distance| right - Vec2::X * distance;
            if tool_button(ui, point(20.), icons::CLOSE, "Close (Escape)", false, true) {
                self.settings.dismiss = true;
            }
            if tool_button(
                ui,
                point(46.),
                if self.settings.expanded {
                    icons::SCREEN_NORMAL
                } else {
                    icons::SCREEN_FULL
                },
                "Toggle Maximize",
                false,
                true,
            ) {
                self.settings.expanded ^= true;
                ctx.request_repaint();
            }
            if tool_button(
                ui,
                point(72.),
                icons::WINDOW_COMPACT,
                "Open in Editor Group",
                false,
                true,
            ) {
                dock = true;
            }
            if pane != Pane::Trust {
                p.line_segment(
                    [point(87.5) - Vec2::Y * 8., point(87.5) + Vec2::Y * 8.],
                    Stroke::new(1., INPUT_BORDER()),
                );
                if tool_button(
                    ui,
                    point(104.),
                    icons::GO_TO_FILE,
                    if pane == Pane::Keys {
                        "Open Keyboard Shortcuts (JSON)"
                    } else {
                        "Open Settings (JSON)"
                    },
                    false,
                    true,
                ) {
                    show_json = true;
                }
            }
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(body)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    ui.set_clip_rect(body.intersect(ui.clip_rect()));
                    match pane {
                        Pane::Settings => self.draw_settings_editor(ui, body),
                        Pane::Keys => self.draw_keybindings_editor(ui, body),
                        Pane::Trust => self.draw_trust_editor(ui, body),
                    }
                },
            );
            p.rect_stroke(
                rect,
                radius,
                Stroke::new(1., mix(BG(), BORDER(), 0.75)),
                StrokeKind::Inside,
            );
        });
        if !result.is_top_modal && self.settings.pane.is_some() {
            // A modal is measured before its first interactive frame.
            self.settings.focus = true;
            ctx.request_repaint();
        }
        if self.settings.dismiss
            || (result.backdrop_response.clicked() && !popup_open)
            || dock
            || show_json
        {
            self.close_preferences();
            if dock {
                self.settings.focus = true;
                self.editor_focus_request = false;
                match pane {
                    Pane::Settings => self.dock_settings(),
                    Pane::Keys => self.dock_keybindings(),
                    Pane::Trust => self.dock_trust(),
                }
            } else if show_json {
                if pane == Pane::Settings {
                    self.open_settings_json(self.settings_scope_workspace);
                } else {
                    self.open_user_keybindings_json();
                }
            }
            ctx.request_repaint();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modal_bounds_follow_the_available_workbench() {
        for (width, height, w, h) in [
            (1440., 900., 1152., 672.),
            (800., 520., 640., 368.),
            (1920., 1080., 1400., 816.),
        ] {
            let root = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height));
            assert_eq!(modal_size(root, false), Vec2::new(w, h));
            assert_eq!(modal_size(root, true), root.size());
        }
    }
    #[test]
    fn settings_keep_json_types_and_decline_invalid_numbers() {
        assert_eq!(catalog::parse("editor.tabSize", "4").unwrap(), json!(4));
        assert_eq!(
            catalog::parse("editor.formatOnSave", "false").unwrap(),
            json!(false)
        );
        assert_eq!(catalog::parse("files.eol", "CRLF").unwrap(), json!("\r\n"));
        for invalid in ["NaN", "", "99", "0", "4.5"] {
            assert!(catalog::parse("editor.tabSize", invalid).is_err());
        }
    }
}
