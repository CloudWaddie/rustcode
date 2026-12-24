//! Source text, minimap and overview ruler share exactly the same boundaries,
//! including inside split groups and the Markdown side-by-side view.
use super::*;

#[derive(Debug)]
pub(super) struct EditorLayout {
    pub text: Rect,
    pub gutter: Rect,
    pub minimap: Rect,
    pub ruler: Rect,
}

impl EditorLayout {
    fn measure(rect: Rect, enabled: bool, left: bool, numbers: bool, digits: usize) -> Self {
        let scrollbar = 14.0_f32.min(rect.width() * 0.12);
        let ruler = Rect::from_min_max(Pos2::new(rect.right() - scrollbar, rect.top()), rect.max);
        let map = if enabled && rect.width() >= 300. {
            (rect.width() * 0.15).round().min(82.)
        } else {
            0.
        };
        let map_x = if left {
            rect.left()
        } else {
            ruler.left() - map
        };
        let minimap =
            Rect::from_min_size(Pos2::new(map_x, rect.top()), Vec2::new(map, rect.height()));
        let x = if left { minimap.right() } else { rect.left() };
        let gutter_width = if numbers {
            70. + digits.saturating_sub(3) as f32 * 8.
        } else {
            43.
        };
        let gutter = Rect::from_min_size(
            Pos2::new(x, rect.top()),
            Vec2::new(gutter_width.min(rect.width() * 0.43), rect.height()),
        );
        let text = Rect::from_min_max(
            gutter.right_top(),
            if left {
                ruler.left_bottom()
            } else {
                minimap.left_bottom()
            },
        );
        Self {
            text,
            gutter,
            minimap,
            ruler,
        }
    }
}

impl VSCodeClone {
    pub(super) fn editor_layout(&self, rect: Rect) -> EditorLayout {
        let left = self.str_setting("editor.minimap.side", "right") == "left";
        let digits = self.tabs.get(self.active_tab).map_or(3, |t| {
            editor_line_count(&t.content).max(1).ilog10() as usize + 1
        });
        EditorLayout::measure(
            rect,
            self.minimap_enabled,
            left,
            self.line_numbers_enabled,
            digits,
        )
    }

    pub(super) fn draw_editor_chrome(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let EditorLayout {
            minimap,
            ruler: scroll_rect,
            ..
        } = self.editor_layout(rect);
        if minimap.is_positive() {
            p.rect_filled(minimap, 0, EDITOR_BG());
            if let Some(tab) = self.tabs.get(self.active_tab).filter(|t| !t.welcome) {
                let mini_x = minimap.left() + 8.0;
                let line_count = editor_line_count(&tab.content);
                let total_mini_h = line_count as f32 * 2.0;
                let viewport_mini_y = (self.editor_scroll / editor_line_height()) * 2.0;
                let viewport_h = (rect.height() / editor_line_height()) * 2.0;
                let mini_offset = if total_mini_h <= minimap.height() {
                    0.0
                } else {
                    (viewport_mini_y + viewport_h * 0.5 - minimap.height() * 0.5)
                        .clamp(0.0, total_mini_h - minimap.height())
                };
                let first_mini_line = (mini_offset / 2.0).floor().max(0.0) as usize;
                let visible_mini_lines = (minimap.height() / 2.0).ceil() as usize + 2;
                let syntax = tab.syntax.get(
                    &tab.content,
                    &Self::syntax_extension_for(tab),
                    self.custom_setting("editor.bracketPairColorization.enabled", true),
                );
                let (tab_size, _) = self.indentation();
                let mut glyphs = egui::Mesh::default();
                let max_columns = (minimap.width() - 8.).max(0.) as usize;
                let dirty = tab.dirty();
                let saved_lines: Vec<&str> = if dirty {
                    tab.saved.lines().collect()
                } else {
                    Vec::new()
                };
                let mp = ui
                    .painter()
                    .with_clip_rect(minimap.intersect(ui.clip_rect()));
                for (offset, line) in tab
                    .content
                    .lines()
                    .skip(first_mini_line)
                    .take(visible_mini_lines)
                    .enumerate()
                {
                    let line_index = first_mini_line + offset;
                    let y = minimap.top() + line_index as f32 * 2.0 - mini_offset;
                    let trimmed = line.trim();
                    // Section headers (// MARK: / // #region / // region)
                    if let Some(hdr) = trimmed
                        .strip_prefix("// MARK:")
                        .or_else(|| trimmed.strip_prefix("// #region"))
                        .or_else(|| trimmed.strip_prefix("// region "))
                        .or_else(|| trimmed.strip_prefix("# MARK:"))
                    {
                        let label = hdr.trim().trim_start_matches('-').trim();
                        if !label.is_empty() {
                            mp.rect_filled(
                                Rect::from_min_size(
                                    Pos2::new(minimap.left(), y - 1.0),
                                    Vec2::new(minimap.width(), 11.0),
                                ),
                                CornerRadius::ZERO,
                                Color32::from_rgba_unmultiplied(0x18, 0x19, 0x1a, 210),
                            );
                            mp.text(
                                Pos2::new(minimap.left() + 6.0, y + 4.5),
                                Align2::LEFT_CENTER,
                                label.chars().take(14).collect::<String>(),
                                bold(8.5),
                                FG(),
                            );
                        }
                    }
                    // Modified/added line marker on minimap left gutter
                    if dirty && saved_lines.get(line_index).copied() != Some(line) {
                        let gcol = if line_index >= saved_lines.len() {
                            Color32::from_rgb(0x58, 0x7c, 0x0c)
                        } else {
                            Color32::from_rgb(0x0c, 0x7d, 0x9d)
                        };
                        mp.rect_filled(
                            Rect::from_min_size(
                                Pos2::new(minimap.left() + 1.0, y),
                                Vec2::new(2.0, 2.0),
                            ),
                            CornerRadius::ZERO,
                            gcol,
                        );
                    }
                    // Search match highlight on minimap
                    if self.find.belongs_to(tab.view_id) {
                        if self.find.has_match(line_index) {
                            mp.rect_filled(
                                Rect::from_min_size(
                                    Pos2::new(minimap.left() + 4.0, y),
                                    Vec2::new(minimap.width() - 8.0, 2.0),
                                ),
                                CornerRadius::ZERO,
                                Color32::from_rgba_unmultiplied(0x3a, 0x94, 0xbc, 175),
                            );
                        }
                    }
                    let Some(bytes) = syntax.line_bytes(line_index) else {
                        continue;
                    };
                    let sections = &syntax.job.sections;
                    let mut token = sections.partition_point(|t| t.byte_range.end.0 <= bytes.start);
                    let mut column = 0;
                    for (at, ch) in line.char_indices() {
                        if column >= max_columns {
                            break;
                        }
                        if ch == '\t' {
                            column += tab_size - column % tab_size;
                            continue;
                        }
                        if !ch.is_whitespace() {
                            while token < sections.len()
                                && sections[token].byte_range.end.0 <= bytes.start + at
                            {
                                token += 1;
                            }
                            let color = sections
                                .get(token)
                                .map_or_else(EDITOR_FG, |s| s.format.color);
                            let density = match ch {
                                '.' | ',' | ':' | ';' | '-' | '_' | '\'' | '"' => 38,
                                '(' | ')' | '[' | ']' | '{' | '}' | '/' | '!' | 'i' | 'l' | '|' => {
                                    58
                                }
                                'm' | 'w' | 'W' | 'M' | '#' | '@' => 124,
                                _ if ch.is_uppercase() => 106,
                                _ => 87,
                            };
                            let x = mini_x + column as f32;
                            for (dy, alpha) in [(0., density), (1., density * 4 / 5)] {
                                glyphs.add_colored_rect(
                                    Rect::from_min_size(Pos2::new(x, y + dy), Vec2::splat(1.)),
                                    Color32::from_rgba_unmultiplied(
                                        color.r(),
                                        color.g(),
                                        color.b(),
                                        alpha as u8,
                                    ),
                                );
                            }
                        }
                        column += 1;
                    }
                }
                mp.add(egui::Shape::mesh(glyphs));
                let viewport_y = minimap.top() + viewport_mini_y - mini_offset;
                let viewport_rect = Rect::from_min_size(
                    Pos2::new(minimap.left(), viewport_y),
                    Vec2::new(minimap.width(), viewport_h),
                );
                let mini_resp = ui.interact(
                    minimap,
                    ui.scope_id().with("minimap-hover"),
                    Sense::click_and_drag(),
                );
                if mini_resp.hovered() || mini_resp.dragged() {
                    mp.rect_filled(
                        viewport_rect,
                        CornerRadius::ZERO,
                        Color32::from_white_alpha(12),
                    );
                    mp.rect_stroke(
                        viewport_rect,
                        CornerRadius::ZERO,
                        Stroke::new(1.0, Color32::from_white_alpha(18)),
                        StrokeKind::Inside,
                    );
                }
                if mini_resp.clicked() || mini_resp.dragged() {
                    if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                        let target_line = ((pos.y - minimap.top() + mini_offset) / 2.0).max(0.0);
                        let max_ed_scroll =
                            (line_count as f32 * editor_line_height() - rect.height() + 40.0)
                                .max(0.0);
                        self.editor_scroll_target = Some(
                            (target_line * editor_line_height() - rect.height() * 0.5)
                                .clamp(0.0, max_ed_scroll),
                        );
                    }
                }
                if let Some(path) = tab.path.as_ref() {
                    for diagnostics in [
                        &self.lsp_diagnostics,
                        &self.task_diagnostics,
                        &self.extension_diagnostics,
                    ]
                    .into_iter()
                    .filter_map(|source| source.get(path))
                    {
                        for (line, _, _, _, _, severity) in diagnostics {
                            let y = minimap.top() + *line as f32 * 2.0 - mini_offset;
                            if y > minimap.top() && y < minimap.bottom() {
                                let color = if *severity == 1 {
                                    Color32::from_rgb(0xe5, 0x14, 0x28)
                                } else {
                                    Color32::from_rgb(0xe5, 0xba, 0x7d)
                                };
                                mp.rect_filled(
                                    Rect::from_min_size(
                                        Pos2::new(minimap.right() - 5.0, y),
                                        Vec2::new(4.0, 2.0),
                                    ),
                                    CornerRadius::ZERO,
                                    color,
                                );
                            }
                        }
                    }
                }
            }
        }
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let logical = editor_line_count(&tab.content).max(1);
        let line_count =
            if self.custom_setting("editor.folding", true) && !tab.folded_lines.is_empty() {
                let lines: Vec<_> = tab.content.lines().collect();
                logical
                    .saturating_sub(folded_hidden_lines(&lines, &tab.folded_lines).len())
                    .max(1)
            } else {
                logical
            };
        let lh = editor_line_height();
        let visible = rect.height().max(1.);
        let content = self
            .editor_content_height
            .max(line_count as f32 * lh)
            .max(visible);
        let max_offset = content - visible;
        p.rect_filled(scroll_rect, 0, EDITOR_BG());
        vline(
            &p,
            scroll_rect,
            scroll_rect.left() + 0.5,
            mix(EDITOR_BG(), BORDER(), 0.5),
        );
        let show_thumb = ui.input(|i| i.pointer.hover_pos().is_some_and(|pos| rect.contains(pos)))
            || ui
                .ctx()
                .is_being_dragged(ui.scope_id().with("editor-scroll-thumb"));
        if max_offset > 0.5 && show_thumb {
            let h = (visible * visible / content).clamp(18.0_f32.min(visible), visible);
            let travel = visible - h;
            let top = scroll_rect.top() + travel * (self.editor_scroll / max_offset).clamp(0., 1.);
            let thumb = Rect::from_min_size(
                Pos2::new(scroll_rect.left() + 1., top),
                Vec2::new((scroll_rect.width() - 1.).max(1.), h),
            );
            let id = ui.scope_id().with("editor-scroll-thumb");
            let resp = ui.interact(scroll_rect, id, Sense::click_and_drag());
            let hover = ui.input(|i| i.pointer.hover_pos().is_some_and(|pos| thumb.contains(pos)));
            let alpha = if resp.dragged() {
                0.62
            } else if hover {
                0.48
            } else {
                0.30
            };
            p.rect_filled(thumb, 0, mix(EDITOR_BG(), FG_DIM(), alpha));
            if let Some(pos) = resp.interact_pointer_pos() {
                if resp.drag_started() {
                    let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
                    let grab = if thumb.contains(start) {
                        start.y - top
                    } else {
                        h * 0.5
                    };
                    ui.data_mut(|d| d.insert_temp(id, grab));
                }
                if resp.dragged() || (resp.clicked() && !thumb.contains(pos)) {
                    let grab = if resp.clicked() {
                        h * 0.5
                    } else {
                        ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(h * 0.5)
                    };
                    let dest = (pos.y - scroll_rect.top() - grab) / travel.max(1.);
                    self.editor_scroll_target = Some(dest.clamp(0., 1.) * max_offset);
                    self.editor_scroll = self.editor_scroll_target.unwrap_or(0.);
                    ui.ctx().request_repaint();
                }
            }
        }
        let ruler_x = scroll_rect.right() - 6.;
        let ruler_y = |line: usize| rect.top() + (line as f32 * lh / content) * visible;
        let cy = ruler_y(tab.cursor_line);
        p.rect_filled(
            Rect::from_min_size(
                Pos2::new(scroll_rect.left() + 1., cy),
                Vec2::new((scroll_rect.width() - 1.).max(1.), 2.),
            ),
            0,
            mix(EDITOR_BG(), FG(), 0.62),
        );
        if self
            .tabs
            .get(self.active_tab)
            .is_some_and(|t| self.find.belongs_to(t.view_id))
        {
            for line in self.find.lines() {
                p.rect_filled(
                    Rect::from_min_size(Pos2::new(ruler_x, ruler_y(line)), Vec2::new(5.0, 2.0)),
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(0x3a, 0x94, 0xbc, 153),
                );
            }
        }
        if let Some(path) = self
            .tabs
            .get(self.active_tab)
            .and_then(|tab| tab.path.clone())
        {
            for diagnostics in [&self.lsp_diagnostics, &self.extension_diagnostics]
                .into_iter()
                .filter_map(|source| source.get(&path))
            {
                for (line, _, _, _, _, severity) in diagnostics {
                    let color = if *severity == 1 {
                        Color32::from_rgb(0xe5, 0x14, 0x28)
                    } else {
                        Color32::from_rgb(0xe5, 0xba, 0x7d)
                    };
                    p.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(ruler_x, ruler_y(*line)),
                            Vec2::new(5.0, 2.5),
                        ),
                        CornerRadius::ZERO,
                        color,
                    );
                }
            }
            if let Some(relative) = path
                .strip_prefix(&self.workspace)
                .ok()
                .map(|p| p.to_path_buf())
            {
                if let Some(diff) = self.git_diff_cache.get(&relative) {
                    for (line, kind) in diff {
                        let color = match *kind {
                            'a' => Color32::from_rgb(0x58, 0x73, 0x41),
                            'm' => Color32::from_rgb(0x1b, 0x81, 0xa8),
                            _ => Color32::from_rgb(0x9c, 0x6a, 0x30),
                        };
                        p.rect_filled(
                            Rect::from_min_size(
                                Pos2::new(ruler_x, ruler_y(*line)),
                                Vec2::new(5.0, 2.0),
                            ),
                            CornerRadius::ZERO,
                            color,
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_surfaces_fit_and_meet_at_every_width() {
        for width in [42., 100., 180., 299., 300., 401., 790., 2100.] {
            for left in [false, true] {
                for enabled in [false, true] {
                    let rect = Rect::from_min_size(Pos2::new(7., 12.), Vec2::new(width, 400.));
                    let layout = EditorLayout::measure(rect, enabled, left, true, 5);
                    assert!(layout.text.width() > 0.);
                    assert_eq!(layout.text.left(), layout.gutter.right());
                    assert_eq!(layout.ruler.right(), rect.right());
                    let sum = layout.text.width()
                        + layout.gutter.width()
                        + layout.minimap.width()
                        + layout.ruler.width();
                    assert!((sum - width).abs() < 0.01);
                    if width < 300. || !enabled {
                        assert_eq!(layout.minimap.width(), 0.);
                    }
                }
            }
        }
    }
}
