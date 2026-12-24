//! Editor groups own independent view state while sharing document content.
use super::*;
mod anchors;
mod catalog;
mod tree;
pub(super) use catalog::COMMANDS;
mod actions;
mod drag;
mod grid;
pub(super) use drag::Source;
mod pair;
mod view;
pub(super) use grid::Grid;
pub(super) use pair::Pair;
pub(super) use tree::Direction;
use tree::Tree;

fn merge_views(into: &mut Vec<EditorTab>, from: Vec<EditorTab>) {
    for mut tab in from {
        if into.iter().any(|other| {
            tab.same_view_kind(other)
                || (tab.welcome && other.welcome)
                || (tab.settings_ui && other.settings_ui)
                || (tab.keybindings_ui && other.keybindings_ui)
        }) {
            continue;
        }
        if into.iter().any(EditorTab::replaceable) {
            tab.preview = false;
        }
        into.push(tab);
    }
    into.sort_by_key(|t| !t.pinned);
}

impl VSCodeClone {
    pub(super) fn sync_split_editor_documents(&mut self) {
        self.mount(self.focused_editor_group);
        let (source, index) = (&mut self.tabs, self.active_tab);
        if let Some((tab, peers)) = source.split_at_mut_checked(index).and_then(|(left, tail)| {
            let (tab, rest) = tail.split_first_mut()?;
            Some((tab, left.iter_mut().chain(rest)))
        }) {
            tab.update_pair();
            for peer in peers.chain(self.grid.other_tabs_mut()) {
                if tab.same_document(peer) {
                    tab.update_copy(peer);
                }
            }
        }
        if self.scroll_locked {
            self.grid.align_scroll(self.editor_scroll);
        }
        self.prune_groups();
        self.grid.remember(self.focused_editor_group);
    }

    pub(super) fn close_other_tabs(&mut self) {
        self.close_queue = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, t)| *i != self.active_tab && !t.pinned)
            .map(|(_, t)| t.view_id)
            .collect();
        self.continue_closing();
    }

    pub(super) fn close_all_editors(&mut self) {
        self.close_queue = self
            .tabs
            .iter()
            .chain(self.grid.other_tabs())
            .filter(|t| !t.pinned)
            .map(|t| t.view_id)
            .collect();
        self.continue_closing();
    }

    pub(super) fn close_editor_group(&mut self) {
        self.grid.close_empty();
        self.close_queue = self.tabs.iter().map(|t| t.view_id).collect();
        self.continue_closing();
    }

    pub(super) fn close_tabs_to_right(&mut self) {
        self.close_queue = self
            .tabs
            .iter()
            .skip(self.active_tab + 1)
            .filter(|t| !t.pinned)
            .map(|t| t.view_id)
            .collect();
        self.continue_closing();
    }

    pub(super) fn continue_closing(&mut self) {
        while self.confirm_close.is_none() {
            let Some(id) = self.close_queue.pop() else {
                break;
            };
            if let Some(group) = self.group_of_view(id) {
                self.focus_group(group);
            }
            if let Some(index) = self.tabs.iter().position(|t| t.view_id == id) {
                self.close_tab(index);
            }
        }
    }

    pub(super) fn draw_confirm_close(&mut self, ui: &mut Ui, root: Rect) {
        let Some(id) = self.confirm_close else { return };
        if let Some(group) = self.group_of_view(id) {
            self.focus_group(group);
        }
        let mut proceed = false;
        if let Some(index) = self.tabs.iter().position(|t| t.view_id == id) {
            let title = self.tabs[index].title.clone();
            let width = (root.width() - 32.).clamp(240., 490.);
            let dialog = Rect::from_center_size(root.center(), Vec2::new(width, 158.));
            let p = ui.painter().clone();
            p.rect_filled(root, 0, Color32::from_black_alpha(100));
            // Consume background clicks, including on a newly opened dialog.
            ui.interact(
                root,
                ui.scope_id().with("confirm-close-shade"),
                Sense::click_and_drag(),
            );
            controls::popup(&p, dialog);
            let line = |y: f32| {
                Rect::from_min_size(dialog.min + Vec2::new(20., y), Vec2::new(width - 40., 24.))
            };
            controls::label(
                &p,
                line(13.),
                "Do you want to save your changes?",
                bold(14.),
                FG_BRIGHT(),
            );
            controls::label(&p, line(41.), &title, font(13.), FG());
            controls::label(
                &p,
                line(65.),
                "Your changes will be lost if you don’t save them.",
                font(12.),
                FG_DIM(),
            );
            let button = |right: f32, w: f32| {
                Rect::from_min_size(
                    Pos2::new(dialog.right() - right, dialog.bottom() - 46.),
                    Vec2::new(w, 28.),
                )
            };
            let save = Self::text_button(ui, button(94., 76.), "Save", "confirm-save", true)
                || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
            let discard = Self::text_button(
                ui,
                button(202., 99.),
                "Don't Save",
                "confirm-discard",
                false,
            );
            let cancel =
                Self::text_button(ui, button(288., 77.), "Cancel", "confirm-cancel", false)
                    || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
            if discard || (save && self.save_before_closing(index)) {
                self.remove_tab(index);
                self.confirm_close = None;
                proceed = true;
            } else if cancel || save {
                self.confirm_close = None;
                self.close_queue.clear();
                self.select_tab(index);
            }
        } else {
            self.confirm_close = None;
            proceed = true;
        }
        if proceed {
            self.continue_closing();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merge_keeps_unique_unsaved_editors_and_collapses_duplicates() {
        let mut left = vec![EditorTab::untitled(1), EditorTab::welcome()];
        let mut second = EditorTab::untitled(2);
        second.content = "Important changes".into();
        second.pinned = true;
        let one = left[0].clone();
        merge_views(&mut left, vec![one, second, EditorTab::welcome()]);
        assert_eq!(left.len(), 3);
        assert_eq!(left[0].content, "Important changes");
        assert!(left[0].dirty());
        assert_eq!(left.iter().filter(|t| t.replaceable()).count(), 1);
    }

    #[test]
    fn shared_document_changes_do_not_copy_view_state() {
        let mut left = EditorTab::untitled(1);
        let mut right = EditorTab::untitled(1);
        left.content = "a\nb\n".into();
        left.cursor_line = 1;
        left.update_copy(&mut right);
        assert_eq!(right.content, left.content);
        assert_ne!(right.cursor_line, left.cursor_line);
        assert_ne!(right.view_id, left.view_id);
        assert!(right.dirty());
    }
}
