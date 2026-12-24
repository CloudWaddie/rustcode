//! Native Markdown editors. Both inline and side previews are views of a
//! normal document. Only the view state is separate from the editable source.
use super::*;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};
use tabs::MarkdownMode::{Preview, Side, Source};

mod layout;
mod hover;
pub(super) use hover::{Content as HoverContent, HoverPlan};
mod links;
mod model;
mod navigation;
mod view;

#[derive(Clone, PartialEq)]
struct Options {
    size: f32,
    height: f32,
    breaks: bool,
    linkify: bool,
    typographer: bool,
    front: String,
    ppp: f32,
    palette: Palette,
    embedded: bool,
    notebook: bool,
}
impl Options {
    fn line_height(&self) -> f32 {
        self.size * self.height
    }
}

#[derive(Clone)]
struct Embedded {
    path: PathBuf,
    modified: Option<SystemTime>,
    asset: media::Asset,
    pending: bool,
}

#[derive(Clone, Default)]
pub(super) struct State {
    cache: Option<Rc<layout::Plan>>,
    model: Option<Rc<model::Document>>,
    assets: HashMap<String, Embedded>,
    budget: media::ImageBudget,
    checked: Option<Instant>,
    signature: u64,
    base: links::Base,
    options: Option<Options>,
    size: Vec2,
    pub scroll: f32,
    selection: Option<(usize, usize)>,
    menu_link: Option<String>,
    fragment: Option<String>,
    seek: Option<f32>,
    pub source_seek: Option<f32>,
    source_id: Option<u64>,
    last_source: Option<f32>,
    source_update: Option<f32>,
    pub locked: bool,
    mark: Option<usize>,
}

impl State {
    fn line(&self) -> f32 {
        self.cache
            .as_deref()
            .map_or(0., |plan| plan.line(self.scroll))
    }
    fn collect_images(&mut self, doc: &model::Document) {
        let mut previous = std::mem::take(&mut self.assets);
        for span in doc.blocks.iter().flat_map(|b| {
            let cells = match &b.kind {
                model::Kind::Table(table) => table.rows.as_slice(),
                _ => &[],
            };
            b.spans.iter().chain(cells.iter().flatten().flatten())
        }) {
            let Some(raw) = span.image.as_ref() else {
                continue;
            };
            if self.assets.contains_key(raw) || self.assets.len() >= 64 {
                continue;
            }
            let Some(links::Target::File(path, _)) = self.base.resolve(raw) else {
                continue;
            };
            if !media::supported(&path) {
                continue;
            }
            let image = previous
                .remove(raw)
                .filter(|a| a.path == path)
                .unwrap_or_else(|| Embedded {
                    modified: fs::metadata(&path).and_then(|m| m.modified()).ok(),
                    asset: media::Asset::embedded(&path, &self.budget),
                    path,
                    pending: true,
                });
            self.assets.insert(raw.clone(), image);
        }
    }
    fn refresh_images(&mut self, ctx: &egui::Context) {
        let check = self
            .checked
            .is_none_or(|t| t.elapsed() > Duration::from_secs(1));
        if check {
            self.checked = Some(Instant::now());
        }
        for image in self.assets.values_mut() {
            if check {
                let modified = fs::metadata(&image.path).and_then(|m| m.modified()).ok();
                if modified != image.modified {
                    image.modified = modified;
                    image.asset = media::Asset::embedded(&image.path, &self.budget);
                    image.pending = true;
                }
            }
            if image.pending && !image.asset.pending(ctx) {
                image.pending = false;
                self.cache = None;
            }
        }
    }
    fn prepare(
        &mut self,
        p: &egui::Painter,
        source: &str,
        base: links::Base,
        options: Options,
        size: Vec2,
    ) -> Rc<layout::Plan> {
        let signature = documents::fingerprint(source.as_bytes());
        let changed = self.model.is_none()
            || self.signature != signature
            || self.base != base
            || self.options.as_ref().is_none_or(|o| {
                o.breaks != options.breaks
                    || o.linkify != options.linkify
                    || o.typographer != options.typographer
                    || o.front != options.front
            });
        if changed || self.size != size || self.options.as_ref() != Some(&options) {
            if self.cache.is_some() && self.seek.is_none() && self.scroll > 0. {
                self.seek = Some(self.line());
            }
            self.cache = None;
        }
        if changed {
            let doc = Rc::new(model::configured(
                source,
                options.breaks,
                options.linkify,
                options.typographer,
                &options.front,
            ));
            self.signature = signature;
            self.base = base;
            self.selection = None;
            self.collect_images(&doc);
            self.model = Some(doc);
        }
        self.refresh_images(p.ctx());
        let plan = self
            .cache
            .get_or_insert_with(|| {
                let doc = self.model.as_deref().unwrap();
                let mut plan = layout::layout(
                    p,
                    doc,
                    &options,
                    &self.assets,
                    if options.notebook {
                        size.x
                    } else {
                        (size.x - controls::browser_scroll::WIDTH).max(1.)
                    },
                    size.y,
                );
                if options.embedded && !options.notebook && plan.height <= size.y {
                    plan = layout::layout(p, doc, &options, &self.assets, size.x, size.y);
                }
                self.size = size;
                self.options = Some(options);
                Rc::new(plan)
            })
            .clone();
        if let Some(line) = self.seek.take() {
            self.scroll = plan.top(line);
        }
        if let Some(fragment) = self.fragment.take() {
            if fragment.is_empty() {
                self.scroll = 0.;
            } else if let Some(y) = plan.headings.get(&fragment.to_lowercase()) {
                self.scroll = *y;
            } else if let Some(n) = fragment
                .trim_start_matches(['l', 'L'])
                .parse::<usize>()
                .ok()
            {
                self.scroll = plan.top(n.saturating_sub(1) as f32);
            }
            self.source_update = Some(plan.line(self.scroll));
        }
        self.scroll = self.scroll.clamp(0., (plan.height - size.y).max(0.));
        plan
    }
    pub(super) fn copy(&self, ctx: &egui::Context) {
        if let (Some((a, b)), Some(plan)) = (self.selection, self.cache.as_deref())
            && a != b
        {
            let text = plan
                .plain
                .chars()
                .skip(a.min(b))
                .take(a.abs_diff(b))
                .filter(|&c| c != '\u{fffc}')
                .collect::<String>();
            ctx.copy_text(text);
        }
    }
}

impl EditorTab {
    pub(super) fn markdown_source(&self) -> bool {
        self.markdown_mode == Source
            && self.diff_original.is_none()
            && !self.welcome
            && VSCodeClone::syntax_extension_for(self) == "md"
    }
    fn top_line(&self) -> f32 {
        let row = self.viewport.offset.y / editor_line_height();
        let index = row.floor() as usize;
        let Some(&line) = self.viewport.lines.get(index) else {
            return row;
        };
        let start = self.viewport.first.get(line).copied().unwrap_or(index);
        let end = self
            .viewport
            .first
            .get(line + 1)
            .copied()
            .unwrap_or(self.viewport.lines.len());
        line as f32 + ((row - start as f32) / end.saturating_sub(start).max(1) as f32).clamp(0., 1.)
    }
    pub(super) fn apply_source_seek(&mut self) {
        if let Some(top) = self.md.source_seek.take() {
            let line = top.floor() as usize;
            let start = self.viewport.first.get(line).copied().unwrap_or(line);
            let end = self
                .viewport
                .first
                .get(line + 1)
                .copied()
                .unwrap_or(start + 1);
            self.viewport.offset.y = (start as f32
                + top.fract() * end.saturating_sub(start).max(1) as f32)
                * editor_line_height();
            self.viewport.restoring_scroll = true;
        }
    }
}
impl State {
    pub(super) fn search_text(&self) -> &str {
        self.cache.as_deref().map_or("", |plan| plan.plain.as_str())
    }
    pub(super) fn find_hit(&mut self, at: usize) {
        let Some(plan) = self.cache.as_ref() else {
            return;
        };
        let Some(text) = plan.text.iter().rev().find(|t| t.start <= at) else {
            return;
        };
        let pos = text
            .galley
            .pos_from_cursor(egui::text::CCursor::new(egui::text::CharIndex(
                at - text.start,
            )));
        let y = text.pos.y + pos.top();
        if y < self.scroll + 44. || y + pos.height() > self.scroll + self.size.y {
            self.scroll = (y - self.size.y * 0.4).clamp(0., (plan.height - self.size.y).max(0.));
            self.source_update = Some(plan.line(self.scroll));
        }
    }
}
