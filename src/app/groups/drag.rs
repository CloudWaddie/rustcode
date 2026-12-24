//! Editor drag targets are evaluated after all groups are painted, so a
//! cross-group move never changes the set of views midway through a frame.
use super::*;

pub(in crate::app) enum Source {
    Tab(u64),
    Files(Vec<PathBuf>),
}
#[derive(Default)]
pub(in crate::app) struct Drag {
    pub source: Option<Source>,
    pub tabs: Vec<(usize, usize, Rect)>,
}
impl Drag {
    pub fn clear(&mut self) {
        self.source = None;
        self.tabs.clear();
    }
}
fn drop_region(r: Rect, pos: Pos2) -> (Option<Direction>, Rect) {
    let x = (pos.x - r.left()) / r.width().max(1.);
    let y = (pos.y - r.top()) / r.height().max(1.);
    let left = x.min(1. - x);
    let top = y.min(1. - y);
    let mut area = r;
    let side = if left.min(top) > 0.2 {
        None
    } else if left < top {
        if x < 0.5 {
            area.max.x = r.center().x;
            Some(Direction::Left)
        } else {
            area.min.x = r.center().x;
            Some(Direction::Right)
        }
    } else if y < 0.5 {
        area.max.y = r.center().y;
        Some(Direction::Up)
    } else {
        area.min.y = r.center().y;
        Some(Direction::Down)
    };
    (side, area)
}

impl VSCodeClone {
    pub(in crate::app) fn handle_editor_drop(&mut self, ui: &mut Ui, rect: Rect) {
        if self.grid.drag.source.is_none() {
            return;
        }
        let (Some(pos), released, copy) = ui.input(|i| {
            (
                i.pointer.latest_pos(),
                i.pointer.any_released() || !i.raw.dropped_files.is_empty(),
                i.modifiers.command || i.modifiers.ctrl,
            )
        }) else {
            return;
        };
        let (dest, r) = if self.grid.maximized || !self.grid.split() {
            if !rect.contains(pos) {
                return;
            }
            (self.grid.loaded, rect)
        } else {
            let Some(target) = self
                .grid
                .tree
                .layout(rect)
                .groups
                .into_iter()
                .enumerate()
                .find(|(_, r)| r.contains(pos))
            else {
                return;
            };
            target
        };
        let source = self.grid.drag.source.take().unwrap();
        let source_index = if let Source::Tab(id) = source {
            self.group_of_view(id)
        } else {
            None
        };
        let (tabs, _) = self.group(dest);
        let strip = !tabs.is_empty() && pos.y < r.top() + TAB_H;
        let (side, draw) = if strip {
            if source_index == Some(dest) {
                return;
            }
            (None, Rect::from_min_max(r.min + Vec2::Y * TAB_H, r.max))
        } else {
            let mut body = r;
            if !tabs.is_empty() {
                body.min.y = (r.top() + TAB_H).min(r.bottom());
            }
            drop_region(body, pos)
        };
        if source_index == Some(dest) && (side.is_none() || (tabs.len() == 1 && !copy)) {
            return;
        }
        let insertion = if strip {
            let mut target = (tabs.len(), r.left());
            for &(group, i, slot) in &self.grid.drag.tabs {
                if group == dest {
                    if pos.x < slot.center().x {
                        target = (i, slot.left());
                        break;
                    }
                    target.1 = slot.right();
                }
            }
            Some(target)
        } else {
            None
        };
        if !released {
            ui.ctx().set_cursor_icon(if copy {
                egui::CursorIcon::Copy
            } else {
                egui::CursorIcon::Grabbing
            });
            if let Some((_, x)) = insertion {
                ui.painter()
                    .vline(x, r.top()..=r.top() + TAB_H, Stroke::new(2., FG()));
            } else {
                ui.painter().rect_filled(
                    draw.shrink(1.),
                    3,
                    Color32::from_rgba_unmultiplied(83, 145, 196, 60),
                );
                ui.painter().rect_stroke(
                    draw.shrink(1.),
                    3,
                    Stroke::new(1., controls::focus_border()),
                    StrokeKind::Inside,
                );
            }
            return;
        }
        self.mount(dest);
        let target = if let Some(direction) = side {
            self.grid.insert(direction)
        } else {
            dest
        };
        match source {
            Source::Tab(id) => {
                let Some(src) = self.group_of_view(id) else {
                    return;
                };
                self.focus_group(src);
                let index = self.tabs.iter().position(|t| t.view_id == id).unwrap();
                self.select_tab(index);
                self.transfer_editor(target, !copy);
            }
            Source::Files(paths) => {
                self.focus_group(target);
                for path in paths {
                    self.open_here(path, false);
                }
            }
        }
        if let Some((index, _)) = insertion
            && let Some(tab) = self.tabs.get(self.active_tab)
        {
            let pins = self.tabs.iter().take_while(|t| t.pinned).count();
            let index = if tab.pinned {
                index.min(pins.saturating_sub(1))
            } else {
                index.max(pins)
            };
            self.move_tab(self.active_tab, index.min(self.tabs.len() - 1));
        }
        ui.ctx().request_repaint();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dropping_into_center_or_nearest_edge() {
        let area = Rect::from_min_size(Pos2::new(70., 90.), Vec2::new(620., 330.));
        for (point, expected) in [
            (area.center(), None),
            (area.left_center(), Some(Direction::Left)),
            (area.right_center(), Some(Direction::Right)),
            (area.center_top(), Some(Direction::Up)),
            (area.center_bottom(), Some(Direction::Down)),
        ] {
            let (side, r) = drop_region(area, point);
            assert_eq!(side, expected);
            assert_eq!(
                r.area(),
                if side.is_some() {
                    area.area() / 2.
                } else {
                    area.area()
                }
            );
        }
    }
}
