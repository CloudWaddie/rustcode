use super::*;

impl VSCodeClone {
    pub(in crate::app) fn navigation_keys(&mut self, ctx: &egui::Context) -> bool {
        let sidebar = self.sidebar_visible
            && self.activity == Activity::References
            && self.peek.sidebar.is_some();
        if let Some(pos) = ctx.input(|i| {
            i.pointer
                .any_pressed()
                .then(|| i.pointer.interact_pos())
                .flatten()
        }) {
            self.peek.side_focus = sidebar && self.peek.side_rect.is_some_and(|r| r.contains(pos));
            if self.peek.inline.is_some()
                && !self.peek.contains(pos)
                && !self.custom_setting("editor.stablePeek", false)
            {
                self.peek.close();
            }
        }
        let pressed = ctx.input(|i| {
            i.events.iter().find_map(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !controls::is_modifier(*key) => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, mods)) = pressed else {
            return false;
        };
        let inline = self.peek.inline.is_some();
        if key == Key::Escape && (inline || self.peek.pending.is_some()) {
            self.peek.cancel_query();
            self.peek.close();
            self.editor_focus_request = true;
            self.peek.side_focus = false;
        } else if !inline && !(sidebar && (self.peek.side_focus || key == Key::F4)) {
            return false;
        } else if key == Key::Escape {
            self.peek.side_focus = false;
            self.editor_focus_request = true;
        } else {
            let Some(result) = (if inline {
                self.peek.inline.as_mut()
            } else {
                self.peek.sidebar.as_mut()
            }) else {
                return false;
            };
            let mut open = false;
            match key {
                Key::F4 => {
                    result.navigate(if mods.shift { -1 } else { 1 });
                    open = !inline;
                }
                Key::ArrowUp
                | Key::ArrowDown
                | Key::ArrowRight
                | Key::ArrowLeft
                | Key::PageUp
                | Key::PageDown
                | Key::Home
                | Key::End
                    if mods.is_none() =>
                {
                    result.move_tree(key)
                }
                Key::Enter | Key::Space => match result.focus {
                    Row::Hit(_) => open = key == Key::Enter || !inline,
                    file => result.choose(file, true),
                },
                Key::Delete if !inline => result.remove(result.focus),
                Key::C if mods.ctrl || mods.command => {
                    if !inline || self.peek.preview.on_tree {
                        let text = match result.focus {
                            Row::Hit(i) => result.hits[i].text.clone(),
                            Row::File(i) => result.hits[result.groups[i].first]
                                .location
                                .path
                                .display()
                                .to_string(),
                        };
                        ctx.copy_text(text);
                    } else {
                        return false;
                    }
                }
                _ => return false,
            }
            if inline && key == Key::F4 {
                let location = result.current().clone();
                let mut results = self.peek.inline.take().unwrap();
                if self.tabs.get(self.active_tab).and_then(|t| t.path.as_ref())
                    != Some(&location.path)
                {
                    self.open_here(location.path.clone(), true);
                }
                self.goto_address(location.address());
                if let Some(tab) = self.tabs.get(self.active_tab) {
                    results.query.view = tab.view_id;
                    results.query.path = location.path.clone();
                    results.query.line = location.line;
                    results.query.column = location.col;
                }
                self.editor_focus_request = false;
                self.peek.inline = Some(results);
                ctx.memory_mut(|m| m.request_focus(egui::Id::unique("peek-tree")));
            } else if result.hits.is_empty() {
                self.peek.sidebar = None;
            } else if open {
                let location = result.current().clone();
                self.open_location(&location, mods.ctrl || mods.command || mods.alt, true);
            }
        }
        ctx.input_mut(|i| {
            i.events.retain(|event| {
                !matches!(event,egui::Event::Key{key:k,..} if *k==key)
                    && !matches!(event,egui::Event::Text(t) if t==" " || t=="\n")
            })
        });
        ctx.request_repaint();
        true
    }
}
