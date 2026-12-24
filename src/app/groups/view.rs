use super::*;

impl VSCodeClone {
    pub(in crate::app) fn paint_groups(&mut self, ui: &mut Ui, rect: Rect) {
        let focus = self.focused_editor_group;
        if !self.grid.split() || self.grid.maximized {
            self.mount(focus);
            self.draw_group_clipped(ui, rect, focus);
            return;
        }
        let layout = self.grid.tree.layout(rect);
        let ids = (0..self.grid.len())
            .map(|i| self.grid.id(i))
            .collect::<Vec<_>>();
        let pointer = ui.input(|i| i.pointer.interact_pos());
        if ui.input(|i| i.pointer.any_pressed())
            && let Some(pos) = pointer
            && let Some(index) = layout.groups.iter().position(|r| r.contains(pos))
            && !layout.sashes.iter().any(|s| s.hit_rect().contains(pos))
        {
            self.focused_editor_group = index;
            self.grid.remember(index);
        }
        // Paint the focused editor last. Do not let an inactive TextEdit
        // consume a key intended for another instance of the same document.
        let active = self.focused_editor_group;
        for i in (0..ids.len())
            .filter(|&i| i != active)
            .chain(std::iter::once(active))
        {
            if let Some(index) = self.grid.index(ids[i]) {
                self.mount(index);
                self.draw_group_clipped(ui, layout.groups[i], index);
            }
        }
        self.mount(self.focused_editor_group);
        if ids.len() != self.grid.len() {
            ui.ctx().request_repaint();
            return;
        }
        for (i, sash) in layout.sashes.iter().enumerate() {
            let r = sash.hit_rect();
            let response = ui.interact(
                r,
                ui.scope_id().with(("editor-sash", i)),
                Sense::click_and_drag(),
            );
            let over = response.hovered() || response.dragged();
            let p = ui.painter();
            if over {
                ui.ctx().set_cursor_icon(sash.cursor());
                if response.dragged() || response.hovered() && ui.input(|i| i.pointer.is_still()) {
                    p.rect_filled(sash.line.expand(1.5), 0, LINK());
                }
            }
            if response.double_clicked() || response.dragged() {
                let pos = if response.double_clicked() {
                    None
                } else {
                    response.interact_pointer_pos().map(|pt| sash.value(pt))
                };
                for split in &layout.sashes {
                    if sash.linked(split) {
                        self.grid.tree.resize(split, pos);
                    }
                }
                ui.ctx().request_repaint();
            }
        }
    }

    pub(in crate::app) fn empty_group(&mut self, ui: &mut Ui, rect: Rect) {
        if !self.grid.split() {
            return;
        }
        let close =
            Rect::from_center_size(rect.right_top() + Vec2::new(-15., 17.), Vec2::splat(24.));
        let button = ui
            .interact(close, ui.scope_id().with("close-group"), Sense::click())
            .on_hover_text("Close Editor Group");
        Self::paint_hover(ui, &button, close, 4, 0x18);
        ui.painter().text(
            close.center(),
            Align2::CENTER_CENTER,
            icons::CLOSE.to_string(),
            font(16.),
            if button.hovered() {
                FG()
            } else if self.grid.loaded == self.focused_editor_group {
                FG_DIM()
            } else {
                mix(FG_DIM(), EDITOR_BG(), 0.5)
            },
        );
        if button.clicked() {
            self.grid.close_empty();
        }
    }
}
