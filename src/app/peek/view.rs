use super::*;
use controls::{label, text_width, tool_button};

#[derive(Default)]
pub(super) struct Preview {
    path: Option<PathBuf>,
    text: String,
    cache: syntax::Cache,
    offset: Vec2,
    selected: Option<usize>,
    size: Vec2,
    pub on_tree: bool,
    pub port: Option<Rect>,
    height_drag: usize,
}

impl State {
    pub fn dismiss(&mut self) {
        self.close();
        self.cancel_query();
    }
    pub fn reserve(&mut self, view: u64, rect: Rect, rows: &mut viewport::Rows) -> Option<usize> {
        if !self.opened(view) {
            return None;
        }
        let line = self.inline.as_ref()?.query.line;
        let available = ((rect.height() / editor_line_height()) as usize)
            .saturating_sub(3)
            .max(4);
        if self.height == 0 {
            self.height = 18;
        }
        let height = self.height.min(available);
        let row = rows.reserve_after(line, height)?;
        self.preview.port = Some(rect);
        Some(row)
    }
    pub fn position(&mut self, port: Rect, row: usize, scroll: &mut f32) {
        let Some(inline) = self.inline.as_mut() else {
            return;
        };
        let h = editor_line_height();
        let available = ((port.height() / h) as usize).saturating_sub(3).max(4);
        let size = self.height.min(available) as f32 * h;
        let start = row as f32 * h;
        if inline.scroll_to || self.rect.is_none_or(|r| r.width() != port.width()) {
            *scroll = scroll
                .max(start + size + h - port.height())
                .min((start - 2. * h).max(0.));
            inline.scroll_to = false;
        }
        let top = port.top() + start - *scroll + 6.;
        self.rect = Some(Rect::from_min_size(
            Pos2::new(port.left(), top),
            Vec2::new(port.width(), (size - 10.).max(26.)),
        ));
        self.preview.port = Some(port);
    }
}

impl Preview {
    fn load(&mut self, location: &Location, buffer: Option<&EditorTab>) {
        if self.path.as_ref() != Some(&location.path) {
            self.path = Some(location.path.clone());
            self.text = buffer
                .map(|tab| tab.content.clone())
                .unwrap_or_else(|| EditorTab::file(location.path.clone()).content);
            self.selected = None;
            self.offset = Vec2::ZERO;
            self.on_tree = true;
        } else if let Some(tab) = buffer
            && self.text != tab.content
        {
            self.text.clone_from(&tab.content);
        }
    }
    fn editor(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        result: &Results,
        colorize: bool,
        tokens: &[(usize, usize, usize, String)],
    ) -> bool {
        if rect.width() < 38. || rect.height() < 15. {
            return false;
        }
        let loc = result.current();
        let ext = loc.path.extension().and_then(|s| s.to_str()).unwrap_or("");
        let syntax = self.cache.get(&self.text, ext, colorize);
        let mut job = syntax.layout(tokens);
        job.wrap.max_width = f32::INFINITY;
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let h = editor_line_height();
        let text_area = Rect::from_min_max(
            rect.left_top() + Vec2::new(70_f32.min(rect.width() * 0.22), 0.),
            rect.right_bottom() - Vec2::new(13., 0.),
        );
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let cp = p.with_clip_rect(text_area.intersect(p.clip_rect()));
        let width = galley.size().x + 18.;
        let content_height = galley.size().y;
        let id = ui
            .scope_id()
            .with(("peek-text", &loc.path, result.query.view));
        let selected_line = loc.line as f32 * h;
        if self.selected != Some(result.selected) || self.size != text_area.size() {
            self.size = text_area.size();
            self.offset.y = (selected_line - text_area.height() / 2. + h * 0.5).max(0.);
            self.selected = Some(result.selected);
            let col = galley.rows.get(loc.line).map_or(0., |row| {
                let n = syntax
                    .line_bytes(loc.line)
                    .map_or(0, |range| scalar_at_utf16_col(&self.text[range], loc.end));
                row.x_offset(egui::text::CharIndex(n.min(row.glyphs.len())))
            });
            self.offset.x = (col - text_area.width() + 20.).max(0.);
        }
        self.offset.y = self
            .offset
            .y
            .clamp(0., (content_height - text_area.height()).max(0.));
        self.offset.x = self.offset.x.clamp(0., (width - text_area.width()).max(0.));
        let origin = text_area.left_top() - self.offset;
        let active = Rect::from_min_size(
            Pos2::new(text_area.left(), origin.y + selected_line),
            Vec2::new(text_area.width(), h),
        );
        cp.rect_filled(active, 0, LINE_HIGHLIGHT());
        let start = (self.offset.y / h) as usize;
        let end = (start + (rect.height() / h).ceil() as usize + 1).min(galley.rows.len());
        for n in start..end {
            let y = origin.y + (n as f32 + 0.5) * h;
            let x = text_area.left() - 26_f32.min((text_area.left() - rect.left()) * 0.38);
            let color = if n == loc.line { FG() } else { FG_DIM() };
            if text_area.left() - rect.left() >= 22. {
                p.text(
                    Pos2::new(x, y),
                    Align2::RIGHT_CENTER,
                    (n + 1).to_string(),
                    editor_mono(),
                    color,
                );
            }
        }
        let gutter = Rect::from_min_max(text_area.right_top(), rect.right_bottom());
        p.vline(
            gutter.left() + 0.5,
            gutter.y_range(),
            Stroke::new(1., mix(BG(), BORDER(), 0.6)),
        );
        for hit in result
            .hits
            .iter()
            .filter(|hit| hit.location.path == loc.path)
        {
            let point = &hit.location;
            let Some(range) = syntax.line_bytes(point.line) else {
                continue;
            };
            let Some(row) = galley.rows.get(point.line) else {
                continue;
            };
            let col = |u| scalar_at_utf16_col(&self.text[range.clone()], u).min(row.glyphs.len());
            let a = row.x_offset(egui::text::CharIndex(col(point.col)));
            let b = row.x_offset(egui::text::CharIndex(col(point.end)));
            let y = point.line as f32 * h;
            cp.rect_filled(
                Rect::from_min_size(origin + Vec2::new(a, y), Vec2::new((b - a).max(1.), h)),
                0,
                mix(BG(), ACCENT(), 0.30),
            );
            let mark_y = gutter.top() + y / content_height.max(rect.height()) * gutter.height();
            p.rect_filled(
                Rect::from_min_size(
                    Pos2::new(gutter.left() + 1., mark_y),
                    Vec2::new(6., h.min(gutter.bottom() - mark_y).max(0.)),
                ),
                0,
                mix(FG_DIM(), ACCENT(), 0.25),
            );
        }
        let mut source = self.text.as_str();
        let mut open = false;
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(text_area)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.set_clip_rect(text_area.intersect(ui.clip_rect()));
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let scroll = egui::ScrollArea::both()
                    .id_salt(id.with("scroll"))
                    .scroll_offset(self.offset)
                    .auto_shrink([false, false])
                    .animated(false)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        egui::TextEdit::multiline(&mut source)
                            .id(id)
                            .margin(Margin::ZERO)
                            .frame(Frame::NONE)
                            .desired_width(width)
                            .font(editor_mono())
                            .text_color(EDITOR_FG())
                            .min_size(Vec2::new(
                                width.max(text_area.width()),
                                content_height.max(text_area.height()),
                            ))
                            .layouter(&mut |_, _, _| galley.clone())
                            .show(ui)
                    });
                open = scroll.inner.response.double_clicked();
                self.offset = scroll.state.clamped_offset();
            },
        );
        controls::scrollbar(ui, id.with("bar"), rect, content_height, &mut self.offset.y);
        if width > text_area.width() && text_area.width() > 30. {
            let w = (text_area.width() * text_area.width() / width).max(20.);
            let travel = text_area.width() - w;
            let track = Rect::from_min_size(
                text_area.left_bottom() - Vec2::Y * 12.,
                Vec2::new(text_area.width(), 12.),
            );
            let resp = ui.interact(track, id.with("horizontal"), Sense::click_and_drag());
            if resp.dragged() && travel > 0. {
                self.offset.x = (self.offset.x
                    + resp.drag_delta().x * (width - text_area.width()) / travel)
                    .clamp(0., width - text_area.width());
            }
            let x = track.left() + travel * self.offset.x / (width - text_area.width());
            let thumb =
                Rect::from_min_size(Pos2::new(x, track.top()), Vec2::new(w, track.height()));
            p.rect_filled(
                thumb,
                3,
                mix(
                    BG(),
                    FG_DIM(),
                    if resp.hovered() || ui.rect_contains_pointer(rect) {
                        0.42
                    } else {
                        0.08
                    },
                ),
            );
        }
        open
    }
}
impl VSCodeClone {
    pub(in crate::app) fn draw_peek(&mut self, ui: &mut Ui) {
        let colorize = self.custom_setting("editor.bracketPairColorization.enabled", true);
        let state = &mut self.peek;
        let (Some(rect), Some(port), Some(result)) =
            (state.rect, state.preview.port, state.inline.as_mut())
        else {
            return;
        };
        let clip = port.intersect(ui.clip_rect());
        if !clip.intersects(rect) || rect.width() < 68. {
            return;
        }
        let mut close = false;
        let mut open = None;
        ui.scope_builder(
            UiBuilder::new().max_rect(rect).id_salt("peek-widget"),
            |ui| {
                ui.set_clip_rect(clip);
                let p = ui.painter().with_clip_rect(clip);
                let id = ui.scope_id();
                let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 25.));
                let body = Rect::from_min_max(header.left_bottom(), rect.max - Vec2::Y);
                p.rect_filled(rect, 0, BG());
                p.rect_filled(header, 0, HOVER());
                p.hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1., BORDER()));
                p.hline(
                    rect.x_range(),
                    rect.bottom() - 0.5,
                    Stroke::new(1., BORDER()),
                );
                close = tool_button(
                    ui,
                    header.right_center() - Vec2::X * 13.,
                    icons::CLOSE,
                    "Close (Escape)",
                    false,
                    true,
                );
                let loc = result.current();
                let title = loc.path.file_name().unwrap_or_default().to_string_lossy();
                let folder = loc.path.parent().unwrap_or(Path::new("")).to_string_lossy();
                let kind = format!(" - {} ({})", result.query.kind.title(), result.hits.len());
                let mut label_rect = Rect::from_min_max(
                    header.left_top() + Vec2::X * 20.,
                    header.right_bottom() - Vec2::X * 31.,
                );
                let right = label_rect.right();
                let name_w = text_width(&p, &title, font(13.));
                let count_w = text_width(&p, &kind, font(13.));
                label_rect.set_width(name_w.min(label_rect.width().max(0.)));
                if ui
                    .interact(label_rect, id.with("jump"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    open = Some((loc.clone(), false));
                }
                label(&p, label_rect, &title, font(13.), FG());
                label_rect.min.x = label_rect.max.x + 5.;
                let extra_w = (right - label_rect.min.x - count_w).max(0.);
                label_rect.set_width(text_width(&p, &folder, font(12.)).min(extra_w));
                label(&p, label_rect, &folder, font(12.), FG_DIM());
                label_rect.min.x = label_rect.max.x;
                label_rect.max.x = right;
                label(&p, label_rect, &kind, font(13.), FG());

                let stacked = rect.width() < 240. && body.height() >= 94.;
                let show_preview = rect.width() >= 240. || stacked;
                let div = if stacked {
                    body.right()
                } else if !show_preview {
                    body.left()
                } else {
                    let frac = if state.fraction > 0. {
                        state.fraction
                    } else {
                        0.7
                    };
                    body.left()
                        + (body.width() * frac)
                            .round()
                            .clamp(125., body.width() - 105.)
                };
                let (left, tree) = if stacked {
                    let split = body.bottom()
                        - (result.rows().len() as f32 * 23.).min(body.height() * 0.45);
                    p.hline(body.x_range(), split - 0.5, Stroke::new(1., BORDER()));
                    (
                        Rect::from_min_max(body.min, Pos2::new(div, split - 1.)),
                        Rect::from_min_max(Pos2::new(body.left(), split), body.max),
                    )
                } else {
                    let left = Rect::from_min_max(body.left_top(), Pos2::new(div, body.bottom()));
                    (left, Rect::from_min_max(left.right_top(), body.max))
                };
                if ui.input(|i| i.pointer.any_pressed()) {
                    if ui.rect_contains_pointer(tree) {
                        state.preview.on_tree = true;
                    } else if ui.rect_contains_pointer(left) {
                        state.preview.on_tree = false;
                    }
                }
                let buffer = self
                    .tabs
                    .iter()
                    .chain(self.grid.other_tabs())
                    .find(|tab| tab.editable() && tab.path.as_ref() == Some(&loc.path));
                state.preview.load(loc, buffer);
                let tokens = self
                    .lsp_semantic_tokens
                    .get(&loc.path)
                    .filter(|_| {
                        self.lsp_versions.get(&loc.path).is_some_and(|(_, hash)| {
                            self.lsp_semantic_requested.get(&loc.path) == Some(hash)
                        })
                    })
                    .map_or(&[][..], Vec::as_slice);
                if show_preview && state.preview.editor(ui, left, result, colorize, tokens) {
                    open = Some((result.current().clone(), false));
                }
                if let Some(action) =
                    tree::draw_tree(ui, tree, result, state.preview.on_tree, false)
                {
                    open = Some(action);
                }
                if show_preview && !stacked {
                    let sash =
                        Rect::from_center_size(tree.left_center(), Vec2::new(5., tree.height()));
                    let drag = ui
                        .interact(sash, id.with("sash"), Sense::click_and_drag())
                        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                    if drag.dragged()
                        && let Some(pos) = drag.interact_pointer_pos()
                    {
                        state.fraction = ((pos.x - body.left()) / body.width()).clamp(0.15, 0.9);
                    } else if drag.double_clicked() {
                        state.fraction = 0.7;
                    }
                    if drag.hovered() || drag.dragged() {
                        p.rect_filled(sash.shrink2(Vec2::new(1., 0.)), 0, ACCENT());
                    }
                }
                let resize =
                    Rect::from_center_size(rect.center_bottom(), Vec2::new(rect.width(), 6.));
                let drag = ui
                    .interact(resize, id.with("height"), Sense::click_and_drag())
                    .on_hover_cursor(egui::CursorIcon::ResizeVertical);
                if drag.drag_started() {
                    state.preview.height_drag = state.height;
                }
                if drag.dragged() {
                    let offset = ui.input(|i| {
                        i.pointer
                            .interact_pos()
                            .zip(i.pointer.press_origin())
                            .map_or(0., |(a, b)| a.y - b.y)
                    });
                    state.height = (state.preview.height_drag as f32
                        + offset / editor_line_height())
                    .round()
                    .clamp(4., 100.) as usize;
                } else if drag.double_clicked() {
                    state.height = 18;
                }
                if drag.hovered() || drag.dragged() {
                    p.hline(rect.x_range(), rect.bottom(), Stroke::new(3., ACCENT()));
                }
            },
        );
        if let Some((loc, side)) = open {
            self.open_location(&loc, side, true);
        } else if close {
            self.peek.close();
            self.editor_focus_request = true;
        }
    }
}
