use super::*;
use controls::{label, text_width};
use std::sync::Arc;

const GAP: f32 = 30.;
const LEFT: f32 = 44.;
const RIGHT: f32 = 16.;
const BAR: f32 = 27.;
const TOP: f32 = 23.;
const PADDING: f32 = 35.;

#[derive(Default, Clone)]
pub(super) struct Card {
    md: markdown::State,
    pub code: syntax::Cache,
    pub pairs: typing::Pairs,
    pub output: output::Outputs,
}
struct LayoutRow {
    index: usize,
    y: f32,
    input: f32,
    output: f32,
    galley: Option<Arc<egui::Galley>>,
    code_left: f32,
    measured: bool,
}
impl LayoutRow {
    fn end(&self) -> f32 {
        self.y + self.input + self.output
    }
}
struct Config {
    path: Option<PathBuf>,
    root: Option<PathBuf>,
    numbers: bool,
    md_size: f32,
    output_size: f32,
    limit: usize,
    readonly: bool,
    focused: bool,
    active: bool,
    toolbar: bool,
    wrap: bool,
    tools: &'static str,
    id: egui::Id,
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(w.max(0.), h.max(0.)))
}

pub(super) fn extension(language: &str) -> &str {
    match language {
        "python" | "python3" | "ipython" => "py",
        "markdown" => "md",
        "raw" => "txt",
        id => picker::document::extension(id),
    }
}
fn code_galley(
    p: &egui::Painter,
    cache: &syntax::Cache,
    source: &str,
    language: &str,
    width: f32,
    wrap: bool,
) -> Arc<egui::Galley> {
    let mut job = cache.get(source, extension(language), true).job.clone();
    job.wrap.max_width = if wrap { width.max(1.) } else { f32::INFINITY };
    job.wrap.break_anywhere = true;
    p.layout_job(job)
}
impl View {
    /// Keep approximate row positions for offscreen cells. Parsing code,
    /// laying out Markdown and decoding images only happen close to the
    /// viewport. Preserve the scroll anchor as estimates become exact.
    fn layout(
        &mut self,
        p: &egui::Painter,
        config: &Config,
        width: f32,
        height: f32,
    ) -> Vec<LayoutRow> {
        self.heights.resize(self.doc.cells.len(), None);
        let mut rows = Vec::with_capacity(self.doc.cells.len());
        let default_h = editor_line_height().round() + 38.;
        let mut y = TOP;
        let mut skip = 0;
        for (i, cell) in self.doc.cells.iter().enumerate() {
            if i < skip {
                continue;
            }
            let markdown = cell.kind == Kind::Markdown && !(i == self.selected && self.editing);
            let numbers = config.numbers && !markdown;
            let code_left = if numbers { PADDING + 19. } else { PADDING };
            let collapsed = markdown && self.folded.contains(&cell.key) && cell.heading().is_some();
            if collapsed {
                skip = self.doc.section_end(i);
            }
            let (old_h, old_out) = self.heights[i].unwrap_or_else(|| {
                let h = if markdown { 60. } else { default_h };
                (h, if cell.outputs().is_empty() { 0. } else { 36. })
            });
            let old_end = y + old_h + old_out;
            let measured = self.doc.cells.len() <= 48
                || (i == self.selected && self.reveal)
                || (y <= self.scroll + 2. * height && old_end >= self.scroll - height);
            if !measured {
                rows.push(LayoutRow {
                    index: i,
                    y,
                    input: old_h,
                    output: old_out,
                    galley: None,
                    code_left,
                    measured: false,
                });
                y = old_end + GAP;
                continue;
            }
            let card = self.cards.entry(cell.key.clone()).or_default();
            let mut galley = None;
            let input = if cell.input_hidden() {
                30.
            } else if markdown {
                let mut h = card.md.cell_height(
                    p,
                    &cell.source,
                    width,
                    config.root.as_deref(),
                    config.path.as_deref(),
                    config.md_size,
                );
                if collapsed {
                    h += 24.;
                }
                h
            } else {
                let g = code_galley(
                    p,
                    &card.code,
                    &cell.source,
                    cell.language(&self.doc.language),
                    width - code_left - 8.,
                    config.wrap,
                );
                let height = g.size().y.max(editor_line_height()).round() + 38.;
                galley = Some(g);
                height
            };
            let output = if cell.outputs().is_empty() {
                0.
            } else if cell.output_hidden() {
                29.
            } else {
                card.output.prepare(
                    p,
                    cell,
                    (width - 20.).max(1.),
                    config.output_size,
                    config.limit,
                    &self.budget,
                )
            };
            if old_end < self.scroll && self.doc.cells.len() > 48 {
                self.scroll += input + output - old_h - old_out;
            }
            self.heights[i] = Some((input, output));
            rows.push(LayoutRow {
                measured: true,
                index: i,
                y,
                input,
                output,
                galley,
                code_left,
            });
            y += input + output + GAP;
        }
        if self.cards.len() > 128 {
            let retain = rows
                .iter()
                .filter(|r| r.measured || r.index == self.selected)
                .map(|r| &self.doc.cells[r.index].key)
                .collect::<HashSet<_>>();
            self.cards.retain(|key, _| retain.contains(key));
        }
        rows
    }
    fn code_cell(
        &mut self,
        ui: &mut Ui,
        id: egui::Id,
        r: Rect,
        row: &LayoutRow,
        g: &Arc<egui::Galley>,
        config: &Config,
    ) -> bool {
        let p = ui.painter().clone();
        let i = row.index;
        let editing = i == self.selected && self.editing;
        let cell = &mut self.doc.cells[i];
        let language = cell.language(&self.doc.language).to_owned();
        let line_h = editor_line_height();
        let bg = themed("notebook.cellEditorBackground", BG());
        let border = if editing && self.focused {
            controls::focus_border()
        } else {
            themed("notebook.cellBorderColor", mix(EDITOR_BG(), FG(), 0.15))
        };
        p.rect_filled(r, 5, bg);
        p.rect_stroke(r, 5, Stroke::new(1., border), StrokeKind::Inside);
        let text = rect(
            r.left() + row.code_left,
            r.top() + 12.,
            r.width() - row.code_left - 7.,
            (r.height() - 38.).max(line_h),
        );
        self.find.paint(&p, text, g, i);
        if config.numbers {
            for (n, _) in cell.source.split('\n').enumerate() {
                let y = text.top() + line_h * (n as f32 + 0.5);
                if y >= ui.clip_rect().top() - line_h && y <= ui.clip_rect().bottom() + line_h {
                    p.text(
                        Pos2::new(text.left() - 15., y),
                        Align2::RIGHT_CENTER,
                        (n + 1).to_string(),
                        editor_mono(),
                        FG_DIM(),
                    );
                }
            }
        }
        let mut hit = false;
        let text_id = id.with("code");
        if editing && !config.readonly && !self.find.input {
            if self.focus && config.active {
                ui.memory_mut(|m| m.request_focus(text_id));
                self.focus = false;
            }
            if let Some((start, end)) = self.cursor.take() {
                use egui::text::{CCursor, CCursorRange};
                let mut state = egui::TextEdit::load_state(ui.ctx(), text_id).unwrap_or_default();
                state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(start),
                    CCursor::new(end),
                )));
                state.store(ui.ctx(), text_id);
                self.selection = (start, end);
            }
            if self.focused {
                let n = line_col_at_char(&cell.source, self.selection.1).0;
                p.rect_filled(
                    rect(
                        text.left(),
                        text.top() + n as f32 * line_h,
                        r.right() - text.left() - 1.,
                        line_h,
                    )
                    .intersect(r.shrink(1.)),
                    0,
                    themed("editor.lineHighlightBackground", ACTIVE()),
                );
            }
            let cache = &self.cards[&cell.key].code;
            let mut layout = |ui: &Ui, buffer: &dyn egui::TextBuffer, _: f32| {
                if g.job.text == buffer.as_str() {
                    g.clone()
                } else {
                    code_galley(
                        ui.painter(),
                        cache,
                        buffer.as_str(),
                        &language,
                        text.width(),
                        config.wrap,
                    )
                }
            };
            let out = ui
                .scope_builder(
                    UiBuilder::new()
                        .max_rect(text)
                        .layout(Layout::top_down(Align::Min)),
                    |ui| {
                        ui.set_clip_rect(text.expand2(Vec2::new(2., 3.)).intersect(ui.clip_rect()));
                        ui.visuals_mut().text_cursor.stroke = Stroke::new(1., EDITOR_FG());
                        ui.visuals_mut().selection.bg_fill =
                            themed("editor.selectionBackground", Color32::from_rgb(38, 79, 120));
                        egui::TextEdit::multiline(&mut cell.source)
                            .id(text_id)
                            .frame(Frame::NONE)
                            .font(editor_mono())
                            .margin(Margin::ZERO)
                            .event_filter(egui::EventFilter {
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                escape: true,
                                tab: true,
                                ..Default::default()
                            })
                            .text_color(EDITOR_FG())
                            .desired_rows(1)
                            .min_size(text.size())
                            .desired_width(text.width())
                            .interactive(config.active)
                            .layouter(&mut layout)
                            .show(ui)
                    },
                )
                .inner;
            if out.response.changed() {
                self.cards
                    .get_mut(&cell.key)
                    .unwrap()
                    .pairs
                    .changed(&g.job.text, &cell.source);
                self.modified = true;
                self.typing = true;
                self.reveal = true;
                ui.ctx().request_repaint();
            }
            if out.response.has_focus() && config.focused {
                self.focused = true;
                if let Some(range) = out.cursor_range {
                    self.selection = (range.secondary.index.0, range.primary.index.0);
                }
            }
            hit = out.response.clicked();
        } else {
            p.with_clip_rect(text.expand(1.).intersect(p.clip_rect()))
                .galley(text.min, g.clone(), EDITOR_FG());
        }
        let name = picker::language_label(&language).unwrap_or_else(|| {
            if language == "raw" {
                "Raw".to_owned()
            } else {
                language
            }
        });
        let width = (text_width(&p, &name, font(12.)) + 10.).min(r.width());
        let language_rect = rect(r.right() - width, r.bottom() - 21., width, 20.);
        let response = ui
            .interact(language_rect, id.with("language"), Sense::click())
            .on_hover_text("Select Cell Language (Ctrl+K M)");
        if response.hovered() {
            p.rect_filled(language_rect, 3, HOVER());
        }
        p.text(
            language_rect.center() - Vec2::Y,
            Align2::CENTER_CENTER,
            name,
            font(12.),
            FG(),
        );
        if response.clicked() {
            self.action = Some(("nb-language", i));
        }
        hit
    }
}
fn button(ui: &mut Ui, id: egui::Id, r: Rect, icon: char, title: &str, tip: &str) -> bool {
    let resp = ui.interact(r, id, Sense::click()).on_hover_text(tip);
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, 4, HOVER());
    }
    let pos = if title.is_empty() {
        r.center()
    } else {
        r.left_center() + Vec2::new(11., 0.)
    };
    p.text(
        pos,
        Align2::CENTER_CENTER,
        icon.to_string(),
        font(16.),
        if title.is_empty() { FG_DIM() } else { FG() },
    );
    if !title.is_empty() {
        label(
            p,
            Rect::from_min_max(r.min + Vec2::new(23., -3.), r.max - Vec2::new(1., 3.)),
            title,
            font(13.),
            FG(),
        );
    }
    resp.clicked()
}

impl View {
    fn toolbar(&mut self, ui: &mut Ui, bar: Rect, config: &Config, session: Option<&Session>) {
        let p = ui.painter().clone();
        let id = config.id.with("toolbar");
        let busy = session.is_some_and(Session::busy);
        let kernel = session.map_or("Select Kernel", |s| s.name.as_str());
        let w = (text_width(&p, kernel, font(13.)) + 31.)
            .min(bar.width().max(100.) * 0.42)
            .min(258.);
        let end = bar.right() - 7. - w;
        let small = bar.width() < 575.;
        let mut x = bar.left() + 8.;
        let top = bar.center().y - 11.;
        if bar.width() > 146.
            && button(
                ui,
                id.with("kernel"),
                rect(end, top, w, 22.),
                '\u{eba2}',
                if w < 90. { "" } else { kernel },
                "Select Kernel",
            )
        {
            self.action = Some(("nb-kernel", self.selected));
        }
        let mut actions = vec![];
        if bar.width() > 510. {
            actions.push((
                icons::SPARKLE,
                "Generate",
                "nb-generate",
                "Generate Cell with Chat",
                96.,
            ));
        }
        actions.push((icons::ADD, "Code", "nb-code", "Add Code Cell", 69.));
        actions.push((
            icons::ADD,
            "Markdown",
            "nb-markdown",
            "Add Markdown Cell",
            105.,
        ));
        if busy {
            actions.push((
                icons::DEBUG_STOP,
                "Interrupt",
                "nb-stop",
                "Interrupt Kernel",
                93.,
            ));
        } else {
            actions.push(('\u{eb9e}', "Run All", "nb-run-all", "Run All", 83.))
        }
        if session.is_some() {
            actions.push((
                icons::DEBUG_RESTART,
                "Restart",
                "nb-restart",
                "Restart Kernel",
                88.,
            ))
        }
        if bar.width() > 860. {
            actions.push((
                '\u{eabf}',
                "Clear All Outputs",
                "nb-clear-all",
                "Clear All Outputs",
                144.,
            ))
        }
        for (icon, name, cmd, tip, width) in actions {
            let w = if small { 24. } else { width };
            if x + w + 28. > end {
                break;
            }
            if matches!(cmd, "nb-run-all" | "nb-stop") {
                p.vline(
                    x - 2.,
                    (top + 3.)..=(top + 19.),
                    Stroke::new(1., FG_DISABLED()),
                );
                x += 2.;
            }
            let (icon, title) = if small && cmd == "nb-markdown" {
                (icons::MARKDOWN, "")
            } else {
                (icon, if small { "" } else { name })
            };
            if button(ui, id.with(cmd), rect(x, top, w, 22.), icon, title, tip) {
                self.action = Some((cmd, self.selected))
            }
            x += w;
        }
        if button(
            ui,
            id.with("more"),
            rect(x, top, 23., 22.),
            icons::ELLIPSIS,
            "",
            "More Actions…",
        ) {
            self.menu = Some((Menu::Toolbar, Pos2::new(x, top + 22.)));
            self.menu_opening = true;
        }
    }

    fn tools(
        &mut self,
        ui: &mut Ui,
        id: egui::Id,
        i: usize,
        input: Rect,
        rendered: bool,
        config: &Config,
    ) {
        let readonly = config.readonly;
        if config.tools == "hidden" {
            return;
        }
        let mut tools = vec![];
        if !readonly && self.focused && input.width() > 280. {
            if rendered {
                tools.extend([
                    (icons::PLAY, "Render Cell", "nb-run"),
                    (icons::EDIT, "Edit Cell", "nb-edit"),
                ]);
            } else {
                tools.extend([
                    ('\u{ebbd}', "Execute Above Cells", "nb-run-above"),
                    ('\u{ebbe}', "Execute Cell and Below", "nb-run-below"),
                ]);
            }
            tools.push(('\u{eb57}', "Split Cell", "nb-split"));
        }
        tools.push((icons::ELLIPSIS, "More Actions…", "nb-menu"));
        if !readonly {
            tools.push((icons::TRASH, "Delete Cell", "nb-delete"))
        }
        let w = tools.len() as f32 * 27.;
        let x = if config.tools == "left" {
            input.left() + 4.
        } else {
            (input.right() - 26. - w).max(input.left())
        };
        let area = rect(x, input.top() - 20., w.min(input.right() - x), 28.);
        let p = ui.painter();
        p.rect_filled(area, 6, PANEL_ALT());
        p.rect_stroke(
            area,
            6,
            Stroke::new(1., themed("notebook.cellToolbarSeparator", INPUT_BORDER())),
            StrokeKind::Inside,
        );
        for (j, (icon, tip, cmd)) in tools.into_iter().enumerate() {
            let pos = area.left_center() + Vec2::X * (j as f32 * 27. + 13.);
            if button(
                ui,
                id.with(cmd),
                Rect::from_center_size(pos, Vec2::splat(23.)),
                icon,
                "",
                tip,
            ) {
                if cmd == "nb-menu" {
                    self.select(i, false);
                    self.menu = Some((Menu::Cell, pos + Vec2::Y * 12.));
                    self.menu_opening = true;
                } else {
                    self.action = Some((cmd, i));
                }
            }
        }
    }
    fn cell(
        &mut self,
        ui: &mut Ui,
        row: &LayoutRow,
        input: Rect,
        config: &Config,
        session: Option<&Session>,
    ) {
        let i = row.index;
        let p = ui.painter().clone();
        let id = config.id.with(("cell", self.doc.cells[i].key.clone()));
        let output = rect(input.left(), input.bottom(), input.width(), row.output);
        let whole = Rect::from_min_max(input.min - Vec2::X * LEFT, output.max + Vec2::X * RIGHT);
        let hovered = ui.rect_contains_pointer(whole.expand2(Vec2::new(0., 10.)));
        let hit = ui.interact(whole.intersect(ui.clip_rect()), id, Sense::click());
        let selected = self.range().contains(&i);
        let active = selected && config.focused && self.focused;
        if selected || hovered {
            let color = if active {
                themed("notebook.focusedCellBorder", controls::focus_border())
            } else {
                themed("notebook.inactiveFocusedCellBorder", BORDER())
            };
            if self.selected != self.anchor && selected {
                p.rect_filled(whole, 2, mix(EDITOR_BG(), ACTIVE(), 0.55));
            }
            p.rect_filled(
                rect(whole.left() + 4., input.top(), 3., input.height()),
                2,
                color,
            );
            if row.output > 0. {
                p.rect_filled(
                    rect(
                        whole.left() + 4.,
                        output.top() + 3.,
                        3.,
                        output.height() - 3.,
                    ),
                    2,
                    color,
                );
            }
        }
        let cell = &self.doc.cells[i];
        let key = cell.key.clone();
        let rendered = cell.kind == Kind::Markdown && !(i == self.selected && self.editing);
        let hidden = cell.input_hidden();
        let output_hidden = cell.output_hidden();
        let left = Pos2::new(input.left() - 18., input.top() + 14.);
        let mut click_edit = false;
        if hidden {
            p.rect_filled(input, 4, ACTIVE());
            label(
                &p,
                input.shrink2(Vec2::new(8., 1.)),
                &format!("{}  {}", icons::ELLIPSIS, cell.title()),
                mono(13.),
                FG_DIM(),
            );
            if button(
                ui,
                id.with("expand"),
                Rect::from_center_size(left, Vec2::splat(22.)),
                icons::CHEVRON_RIGHT,
                "",
                "Expand Cell Input",
            ) {
                self.action = Some(("nb-show-input", i))
            }
        } else if rendered {
            let card = &self.cards[&key];
            if cell.source.is_empty() {
                label(
                    &p,
                    input,
                    "Double-click to edit this Markdown cell",
                    font(config.md_size),
                    FG_DIM(),
                );
            } else if let Some(path) = card.md.paint_cell(ui, id.with("markdown"), input) {
                self.open_link = Some(path)
            }
            if cell.heading().is_some() && (selected || hovered || self.folded.contains(&key)) {
                let collapsed = self.folded.contains(&key);
                if button(
                    ui,
                    id.with("fold"),
                    Rect::from_center_size(left + Vec2::Y * 3., Vec2::splat(21.)),
                    if collapsed {
                        icons::CHEVRON_RIGHT
                    } else {
                        icons::CHEVRON_DOWN
                    },
                    "",
                    "Toggle Section",
                ) {
                    if collapsed {
                        self.folded.remove(&key);
                    } else {
                        self.folded.insert(key.clone());
                    }
                }
                if collapsed {
                    let n = self.doc.section_end(i) - i - 1;
                    label(
                        &p,
                        rect(input.left(), input.bottom() - 23., input.width(), 22.),
                        &format!("{n} hidden cells"),
                        font(13.),
                        FG_DIM(),
                    );
                }
            }
        } else if let Some(galley) = &row.galley {
            click_edit = self.code_cell(ui, id, input, row, galley, config);
            let cell = &self.doc.cells[i];
            if cell.kind == Kind::Code {
                let running = session.is_some_and(|s| s.running(&key));
                let queued = session.is_some_and(|s| s.queued(&key));
                if selected || hovered || running || queued {
                    let (glyph, tip, cmd) = if running || queued {
                        (icons::DEBUG_STOP, "Stop Cell Execution", "nb-stop")
                    } else {
                        (icons::PLAY, "Execute Cell (Ctrl+Enter)", "nb-run")
                    };
                    if button(
                        ui,
                        id.with("play"),
                        Rect::from_center_size(left, Vec2::splat(22.)),
                        glyph,
                        "",
                        tip,
                    ) {
                        self.action = Some((cmd, i))
                    }
                }
                if let Some(n) = cell.raw["execution_count"].as_u64() {
                    p.text(
                        Pos2::new(left.x, input.bottom() - 11.),
                        Align2::CENTER_CENTER,
                        format!("[{n}]"),
                        font(11.),
                        FG_DIM(),
                    );
                } else if running || queued {
                    p.text(
                        Pos2::new(left.x, input.bottom() - 11.),
                        Align2::CENTER_CENTER,
                        "[*]",
                        font(11.),
                        FG_DIM(),
                    );
                }
                if let Some(session) = session {
                    let status = if running {
                        session
                            .running_since
                            .map(|t| ('\u{eb19}', ACCENT(), t.elapsed()))
                    } else {
                        session.completed.get(&key).map(|&(ok, elapsed)| {
                            if ok {
                                (icons::CHECK, Color32::from_rgb(115, 193, 113), elapsed)
                            } else {
                                (icons::ERROR, ERROR(), elapsed)
                            }
                        })
                    };
                    if let Some((icon, color, dur)) = status {
                        let pos = Pos2::new(input.left() + 12., input.bottom() - 11.);
                        p.text(
                            pos,
                            Align2::CENTER_CENTER,
                            icon.to_string(),
                            font(14.),
                            color,
                        );
                        p.text(
                            pos + Vec2::X * 11.,
                            Align2::LEFT_CENTER,
                            format!("{:.1}s", dur.as_secs_f32()),
                            font(11.),
                            FG_DIM(),
                        );
                    }
                }
            }
        }
        if row.output > 0. {
            if self.find.output_hit(i) {
                p.rect_stroke(
                    output,
                    2,
                    Stroke::new(1.5, controls::focus_border()),
                    StrokeKind::Inside,
                );
            }
            let pos = output.left_top() + Vec2::new(-21., 18.);
            if output_hidden {
                if button(
                    ui,
                    id.with("show-output"),
                    Rect::from_center_size(pos, Vec2::splat(22.)),
                    icons::CHEVRON_RIGHT,
                    "",
                    "Expand Cell Output",
                ) {
                    self.action = Some(("nb-show-output", i))
                }
                label(&p, output, "…", font(14.), FG_DIM());
            } else {
                if button(
                    ui,
                    id.with("output-menu"),
                    Rect::from_center_size(pos, Vec2::splat(22.)),
                    icons::ELLIPSIS,
                    "",
                    "More Output Actions…",
                ) {
                    self.select(i, false);
                    self.menu = Some((Menu::Output, pos + Vec2::Y * 12.));
                    self.menu_opening = true;
                }
                self.cards
                    .get_mut(&key)
                    .unwrap()
                    .output
                    .draw(ui, output, id.with("outputs"));
            }
        }
        if (self.selected == i || hovered) && input.width() > 110. {
            self.tools(ui, id, i, input, rendered, config);
        }
        if hit.secondary_clicked() {
            if !selected {
                self.select(i, false);
            }
            self.menu = Some((
                Menu::Cell,
                hit.interact_pointer_pos().unwrap_or(input.center()),
            ));
            self.menu_opening = true;
        } else if click_edit {
            self.focused = true;
        } else if hit.clicked() || hit.double_clicked() {
            let at = hit.interact_pointer_pos().unwrap_or(input.center());
            let extend = ui.input(|i| i.modifiers.shift);
            if hidden && input.contains(at) {
                self.action = Some(("nb-show-input", i))
            } else if input.contains(at)
                && !extend
                && !config.readonly
                && (!rendered || hit.double_clicked())
            {
                let cursor = row.galley.as_ref().map(|g| {
                    g.cursor_from_pos(at - (input.min + Vec2::new(row.code_left, 12.)))
                        .index
                        .0
                });
                self.edit(i, cursor);
                self.reveal = false;
            } else {
                self.select(i, extend);
                self.reveal = false;
            }
        }
    }
}
impl View {
    fn draw(&mut self, ui: &mut Ui, area: Rect, config: &Config, session: Option<&Session>) {
        let p = ui.painter().clone();
        p.rect_filled(area, 0, themed("notebook.editorBackground", EDITOR_BG()));
        if let Some(error) = &self.error {
            let w = (area.width() - 30.).clamp(20., 580.);
            let y = area.center().y - 68.;
            let x = area.center().x - w / 2.;
            p.text(
                Pos2::new(area.center().x, y),
                Align2::CENTER_CENTER,
                "Unable to open notebook",
                font(19.),
                FG_BRIGHT(),
            );
            let explanation = p.layout(error.clone(), font(13.), FG(), w);
            let top = y + 38. + explanation.size().y;
            p.galley(
                Pos2::new(x + (w - explanation.size().x) / 2., y + 21.),
                explanation,
                FG(),
            );
            if VSCodeClone::text_button(
                ui,
                rect(area.center().x - 65., top, 130., 26.),
                "Open as Text",
                "open-json",
                true,
            ) {
                self.action = Some(("nb-source", 0))
            }
            return;
        }
        let mut port = area;
        if config.toolbar {
            port.min.y += BAR;
            self.toolbar(
                ui,
                rect(area.left(), area.top(), area.width(), BAR),
                config,
                session,
            );
        }
        if !port.is_positive() || area.width() < 100. {
            return;
        }
        let width = port.width() - LEFT - RIGHT;
        let hidden = self.menu.is_some();
        if !hidden && ui.rect_contains_pointer(port) {
            let delta = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            self.scroll = (self.scroll - delta).max(0.);
        }
        let reveal = std::mem::take(&mut self.reveal);
        let mut rows = self.layout(&p, config, width, port.height());
        let mut content = 0.;
        for pass in 0..=2 {
            if pass > 0 {
                rows = self.layout(&p, config, width, port.height());
            }
            content = rows.last().map_or(0., |r| r.end() + port.height() * 0.6);
            let max = (content - port.height()).max(0.);
            if reveal && let Some(row) = rows.iter().find(|r| r.index == self.selected) {
                let mut top = row.y;
                let mut h = (row.input + GAP).min(port.height());
                if self.find.output_hit(row.index) {
                    top += row.input;
                    h = (row.output + GAP).min(port.height());
                } else if self.editing
                    && row.input > port.height()
                    && let Some(g) = &row.galley
                {
                    let cursor = g.pos_from_cursor(egui::text::CCursor::new(self.selection.1));
                    top += cursor.top();
                    h = cursor.height() + 45.;
                }
                let inset = if self.find.visible {
                    if self.find.replace { 70. } else { 40. }
                } else {
                    22.
                };
                self.scroll = self
                    .scroll
                    .max(top + h - port.height())
                    .min((top - inset).max(0.));
            }
            self.scroll = self.scroll.clamp(0., max);
            // Page jumps and End can move several viewports in one frame.
            if !rows.iter().any(|r| {
                !r.measured
                    && r.end() >= self.scroll - GAP
                    && r.y <= self.scroll + port.height() + GAP
            }) {
                break;
            }
        }
        if self.focus && !self.editing && config.active {
            self.focus = false;
            ui.memory_mut(|m| m.request_focus(config.id));
        }
        let over = ui.rect_contains_pointer(area);
        if ui.input(|i| i.pointer.any_pressed()) && !hidden {
            self.focused = over && config.active;
        }
        if !config.focused {
            self.focused = false;
        }
        ui.scope_builder(UiBuilder::new().max_rect(port), |ui| {
            ui.set_clip_rect(port.intersect(ui.clip_rect()));
            if hidden {
                ui.disable();
            }
            let start = port.top() - self.scroll.round();
            for row in &rows {
                if !row.measured {
                    continue;
                }
                let input = rect(port.left() + LEFT, start + row.y, width, row.input);
                if start + row.end() >= port.top() - GAP && input.top() <= port.bottom() + GAP {
                    self.cell(ui, row, input, config, session);
                }
            }
            for at in 0..=rows.len() {
                let y = if at == 0 {
                    start + TOP - 12.
                } else {
                    start + rows[at - 1].end() + GAP / 2.
                };
                if !port.y_range().contains(y) {
                    continue;
                }
                let range = rect(port.center().x - 90., y - 11., 180., 22.);
                if ui.rect_contains_pointer(range.expand(4.)) || rows.is_empty() {
                    let index = rows.get(at).map_or(self.doc.cells.len(), |r| r.index);
                    let id = config.id.with(("add", index));
                    for (title, cmd, dx, w) in [
                        ("Code", "nb-code-at", 0., 69.),
                        ("Markdown", "nb-markdown-at", 70., 104.),
                    ] {
                        let r = rect(range.left() + dx, y - 10., w, 20.);
                        p.rect_filled(r, 4, PANEL_ALT());
                        p.rect_stroke(r, 4, Stroke::new(1., BORDER()), StrokeKind::Inside);
                        if button(ui, id.with(cmd), r, icons::ADD, title, title) {
                            self.action = Some((cmd, index))
                        }
                    }
                }
            }
        });
        controls::browser_scroll::bar(
            ui,
            config.id.with("scroll"),
            port,
            content,
            &mut self.scroll,
            true,
        );
    }
}

impl VSCodeClone {
    pub(in crate::app) fn draw_notebook_editor(&mut self, ui: &mut Ui, area: Rect) {
        let tab = &self.tabs[self.active_tab];
        let owner = Owner::of(tab);
        let config = Config {
            id: ui.scope_id().with(("notebook", tab.view_id)),
            path: tab.path.clone(),
            root: tab
                .path
                .as_deref()
                .and_then(|p| self.scope.root(p))
                .map(Path::to_owned),
            numbers: self.str_setting("notebook.lineNumbers", "off") == "on",
            md_size: self
                .num_setting("notebook.markup.fontSize", 17.)
                .clamp(8., 72.),
            output_size: match self.num_setting("notebook.output.fontSize", 0.) {
                s if s > 0. => s.clamp(8., 72.),
                _ => editor_mono().size,
            },
            limit: self
                .num_setting("notebook.output.textLineLimit", 30.)
                .clamp(1., 5000.) as usize,
            readonly: !tab.editable(),
            focused: self.grid.loaded == self.focused_editor_group,
            active: self.grid.loaded == self.focused_editor_group
                && !self.command_palette
                && !self.trust_dialog_open
                && !self.settings.is_open()
                && self.confirm_close.is_none(),
            tools: match self.cell_toolbar_location() {
                "left" => "left",
                "hidden" => "hidden",
                _ => "right",
            },
            toolbar: self.custom_setting("notebook.globalToolbar", true),
            wrap: self.str_setting("editor.wordWrap", "off") != "off",
        };
        let tab = &mut self.tabs[self.active_tab];
        let mut view = tab.take_book();
        view.ensure_find();
        if config.active && self.editor_focus_request {
            self.editor_focus_request = false;
            self.editor_cursor_restore = false;
            if !self.explorer.focused {
                view.focus = true;
                view.focused = true;
            }
        }
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ui.set_clip_rect(area.intersect(ui.clip_rect()));
            view.draw(ui, area, &config, self.notebooks.sessions.get(&owner));
            if config.focused && view.find.visible {
                view.draw_search(
                    ui,
                    area,
                    tab.view_id,
                    if config.toolbar { BAR } else { 0. },
                    !config.readonly,
                );
            }
        });
        if config.focused {
            self.editor_focused = view.focused && view.editing && config.active && !view.find.input;
        }
        let action = view.action.take();
        let link = view.open_link.take();
        if tab.store_book(view) {
            self.last_edit_at = Some(Instant::now())
        }
        if let Some(path) = link {
            self.open_file(path);
            return;
        }
        if let Some((cmd, i)) = action {
            self.book_action(ui.ctx(), cmd, Some(i));
            ui.ctx().request_repaint();
        }
    }
}
