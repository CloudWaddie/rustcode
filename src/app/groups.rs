//! Group operations refer to the focused view. Storage is returned to
//! left/right order at the end of each frame for persistence and file watching.
use super::*;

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
    pub(super) fn split_active_editor(&mut self) {
        let Some(mut copy) = self.tabs.get(self.active_tab).cloned() else {
            return;
        };
        copy.view_id = session::new_editor_id();
        copy.pinned = false;
        copy.preview = false;
        copy.restore_position = true;
        self.editor_split = true;
        if let Some(existing) = self.right_tabs.iter().position(|t| t.same_view_kind(&copy)) {
            self.right_active_tab = existing;
            copy.update_copy(&mut self.right_tabs[existing]);
        } else {
            self.right_tabs.push(copy);
            self.right_active_tab = self.right_tabs.len() - 1;
        }
        self.right_editor_scroll_target = Some(self.editor_scroll);
        self.right_editor_scroll = self.editor_scroll;
        self.focused_editor_group = usize::from(!self.groups_swapped);
        self.editor_focus_request = true;
        self.terminal_focused = false;
    }

    pub(super) fn open_to_side(&mut self, path: PathBuf) {
        self.editor_split = true;
        self.swap_editor_groups();
        self.focused_editor_group = self.groups_swapped as usize;
        self.open_file(path);
        self.swap_editor_groups();
    }

    pub(super) fn sync_split_editor_documents(&mut self) {
        debug_assert!(!self.groups_swapped);
        let (source, index, others) = if self.focused_editor_group == 1 {
            (&mut self.right_tabs, self.right_active_tab, &mut self.tabs)
        } else {
            (&mut self.tabs, self.active_tab, &mut self.right_tabs)
        };
        // A comparison and a plain editor can share the modified buffer
        // even within the same group. Only the active view owns input.
        if let Some((tab, right)) = source.split_at_mut_checked(index).and_then(|(left, tail)| {
            let (tab, rest) = tail.split_first_mut()?;
            Some((tab, left.iter_mut().chain(rest)))
        }) {
            for peer in right.chain(others.iter_mut()) {
                if tab.same_document(peer) {
                    tab.update_copy(peer);
                }
            }
        }
        if self.editor_split {
            if self.scroll_locked {
                if self.focused_editor_group == 1 {
                    if (self.editor_scroll - self.right_editor_scroll).abs() > 0.5 {
                        self.editor_scroll_target = Some(self.right_editor_scroll);
                    }
                } else if (self.right_editor_scroll - self.editor_scroll).abs() > 0.5 {
                    self.right_editor_scroll_target = Some(self.editor_scroll);
                }
            }
        }
        if self.editor_split && self.tabs.is_empty() && !self.right_tabs.is_empty() {
            self.swap_editor_groups();
            self.groups_swapped = false;
            self.group_locked.swap(0, 1);
            self.focused_editor_group = 0;
            self.editor_focus_request = true;
        }
        if self.editor_split && self.right_tabs.is_empty() {
            self.editor_split = false;
            self.editor_focus_request = true;
        }
        if !self.editor_split {
            self.group_locked[1] = false;
            if !self.right_tabs.is_empty() {
                let active = if self.focused_editor_group == 1 {
                    self.right_tabs.get(self.right_active_tab)
                } else {
                    self.tabs.get(self.active_tab)
                }
                .map(|t| (t.view_id, t.path.clone()));
                merge_views(&mut self.tabs, std::mem::take(&mut self.right_tabs));
                self.active_tab = active
                    .and_then(|(view, path)| {
                        self.tabs
                            .iter()
                            .position(|t| t.view_id == view || (path.is_some() && t.path == path))
                    })
                    .unwrap_or(0);
                self.tab_mru.clear();
                self.select_tab(self.active_tab);
            }
            self.focused_editor_group = 0;
            self.right_active_tab = 0;
            self.right_tab_mru.clear();
            self.right_editor_scroll = 0.;
            self.right_editor_scroll_target = None;
        }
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
            .chain(&self.right_tabs)
            .filter(|t| !t.pinned)
            .map(|t| t.view_id)
            .collect();
        self.continue_closing();
    }

    pub(super) fn close_editor_group(&mut self) {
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
            let swap = self.right_tabs.iter().any(|t| t.view_id == id);
            if swap {
                self.swap_editor_groups();
            }
            if let Some(index) = self.tabs.iter().position(|t| t.view_id == id) {
                self.close_tab(index);
            }
            if swap {
                self.swap_editor_groups();
            }
        }
    }

    pub(super) fn draw_confirm_close(&mut self, ui: &mut Ui, root: Rect) {
        let Some(id) = self.confirm_close else { return };
        let swap = self.right_tabs.iter().any(|t| t.view_id == id);
        if swap {
            self.swap_editor_groups();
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
        if swap {
            self.swap_editor_groups();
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
