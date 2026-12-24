//! Shared, non-blocking image resources for media editors and local Markdown
//! images. The decoded pixels and GPU upload live only as long as their views.
use super::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{
    Arc, OnceLock, Weak,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

mod decode;
mod view;
use decode::Decoded;
pub(super) use decode::{icon_image, thumbnail};

pub(super) fn is_svg(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}
pub(super) fn supported(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some(
            "svg"
                | "png"
                | "apng"
                | "jpg"
                | "jpeg"
                | "jfif"
                | "bmp"
                | "gif"
                | "ico"
                | "webp"
                | "tif"
                | "tiff"
        )
    )
}

/// The size limit on an individual decode is insufficient for a document
/// referencing dozens of large pictures. Account for all its animation frames
/// until the last copy of a decoded resource goes away.
#[derive(Clone, Default)]
pub(super) struct ImageBudget(Arc<AtomicUsize>);
struct Reservation(ImageBudget, usize);
impl Drop for Reservation {
    fn drop(&mut self) {
        self.0.0.fetch_sub(self.1, Ordering::Relaxed);
    }
}
impl ImageBudget {
    const PIXELS: usize = 48 * 1024 * 1024;
    fn reserve(&self, pixels: usize) -> Result<Reservation, String> {
        self.0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                current.checked_add(pixels).filter(|n| *n <= Self::PIXELS)
            })
            .map_err(|_| "Too many large images in this preview.".to_owned())?;
        Ok(Reservation(self.clone(), pixels))
    }
}

type ResultSlot = OnceLock<Result<Decoded, String>>;
struct Request {
    path: PathBuf,
    source: Option<Vec<u8>>,
    output: Weak<ResultSlot>,
    budget: Option<ImageBudget>,
}
fn worker() -> &'static mpsc::Sender<Request> {
    static QUEUE: OnceLock<mpsc::Sender<Request>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Request>();
        std::thread::Builder::new()
            .name("image-decoder".into())
            .spawn(move || {
                for request in rx {
                    if request.output.strong_count() == 0 {
                        continue;
                    }
                    let decoded = std::panic::catch_unwind(|| {
                        decode::load(&request.path, request.source.as_deref())
                    })
                    .unwrap_or_else(|_| Err("Cannot decode this image.".into()))
                    .and_then(|mut image| {
                        if let Some(budget) = request.budget {
                            let pixels = image.frames.iter().map(|f| f.pixels.pixels().len()).sum();
                            image.reservation = Some(budget.reserve(pixels)?);
                        }
                        Ok(image)
                    });
                    if let Some(out) = request.output.upgrade() {
                        let _ = out.set(decoded);
                    }
                }
            })
            .expect("start image decoder");
        tx
    })
}

struct Tile {
    position: Rect,
    texture: egui::TextureHandle,
}
struct Upload {
    start: Instant,
    index: usize,
    nearest: bool,
    tiles: Vec<Tile>,
}

#[derive(Clone)]
pub(super) struct Asset {
    loaded: Arc<ResultSlot>,
    gpu: Rc<RefCell<Option<Upload>>>,
}
impl Asset {
    pub(super) fn open(path: &Path, source: Option<&str>) -> Self {
        Self::queue(path, source.map(|text| text.as_bytes().to_vec()), None)
    }
    pub(super) fn embedded(path: &Path, budget: &ImageBudget) -> Self {
        Self::queue(path, None, Some(budget.clone()))
    }
    pub(super) fn output(data: Vec<u8>, vector: bool, budget: &ImageBudget) -> Self {
        Self::queue(
            Path::new(if vector { "output.svg" } else { "output.png" }),
            Some(data),
            Some(budget.clone()),
        )
    }
    fn queue(path: &Path, source: Option<Vec<u8>>, budget: Option<ImageBudget>) -> Self {
        let loaded = Arc::new(OnceLock::new());
        let request = Request {
            path: path.to_owned(),
            source,
            output: Arc::downgrade(&loaded),
            budget,
        };
        if worker().send(request).is_err() {
            let _ = loaded.set(Err("Image decoder unavailable.".into()));
        }
        Self {
            loaded,
            gpu: Default::default(),
        }
    }
    pub(super) fn size(&self) -> Option<Vec2> {
        self.loaded.get()?.as_ref().ok().map(Decoded::size)
    }
    pub(super) fn pending(&self, ctx: &egui::Context) -> bool {
        let loading = self.loaded.get().is_none();
        if loading {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        loading
    }
    pub(super) fn copy(&self, ctx: &egui::Context) {
        if let Some(Ok(image)) = self.loaded.get() {
            let index = self.gpu.borrow().as_ref().map_or(0, |cache| cache.index);
            ctx.copy_image((*image.frames[index].pixels).clone());
        }
    }
    pub(super) fn paint(&self, p: &egui::Painter, target: Rect, pixelated: bool) {
        if !target.is_positive() || !p.clip_rect().intersects(target) {
            return;
        }
        let Some(Ok(image)) = self.loaded.get() else {
            self.pending(p.ctx());
            return;
        };
        let mut gpu = self.gpu.borrow_mut();
        let cache = gpu.get_or_insert_with(|| Upload {
            start: Instant::now(),
            index: usize::MAX,
            tiles: Vec::new(),
            nearest: false,
        });
        let (index, remaining) = image.frame_at(cache.start.elapsed().as_millis() as u64);
        if let Some(remaining) = remaining {
            p.ctx().request_repaint_after(remaining);
        }
        if cache.index != index || pixelated != cache.nearest {
            cache.tiles.clear();
            let pixels = &image.frames[index].pixels;
            let [width, height] = pixels.resolution();
            let options = if pixelated {
                egui::TextureOptions::NEAREST
            } else {
                egui::TextureOptions::LINEAR
            };
            let limit = p.ctx().input(|i| i.max_texture_side).max(1);
            // Tile unusually wide screenshots instead of exceeding the device limit.
            for y in (0..height).step_by(limit) {
                for x in (0..width).step_by(limit) {
                    let (w, h) = ((width - x).min(limit), (height - y).min(limit));
                    let sub = if w == width && h == height {
                        pixels.clone()
                    } else {
                        Arc::new(pixels.region_by_pixels([x, y], [w, h]))
                    };
                    let uv = |u, v| Pos2::new(u as f32 / width as f32, v as f32 / height as f32);
                    let position = Rect::from_min_max(uv(x, y), uv(x + w, y + h));
                    let texture = p.ctx().load_texture("media", sub, options);
                    cache.tiles.push(Tile { position, texture });
                }
            }
            cache.index = index;
            cache.nearest = pixelated;
        }
        for tile in &cache.tiles {
            let pos = |a: Pos2| target.min + a.to_vec2() * target.size();
            let rect = Rect::from_min_max(pos(tile.position.min), pos(tile.position.max));
            if rect.intersects(p.clip_rect()) {
                p.image(
                    tile.texture.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                    Color32::WHITE,
                );
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct ImageView {
    asset: Asset,
    bytes: u64,
    zoom: Option<f32>,
    offset: Vec2,
    port: Vec2,
    source: Option<String>,
    checker: Option<egui::TextureHandle>,
}
impl ImageView {
    pub(super) fn open(path: &Path, source: Option<&str>) -> Self {
        Self {
            asset: Asset::open(path, source),
            bytes: source.map_or_else(
                || fs::metadata(path).map_or(0, |m| m.len()),
                |s| s.len() as u64,
            ),
            zoom: None,
            offset: Vec2::ZERO,
            port: Vec2::ZERO,
            source: source.map(str::to_owned),
            checker: None,
        }
    }
    pub(super) fn refresh(&mut self, path: &Path, source: Option<&str>) {
        let mut next = Self::open(path, source);
        next.zoom = self.zoom;
        next.offset = self.offset;
        *self = next;
    }
    pub(super) fn status(&self) -> (String, Option<(String, String)>) {
        let size = self.asset.size().map(|s| {
            let zoom = self
                .zoom
                .map(|z| format!("{:.0}%", z * 100.))
                .unwrap_or_else(|| "Whole Image".into());
            (format!("{}x{}", s.x, s.y), zoom)
        });
        (bytes_label(self.bytes), size)
    }
    pub(super) fn session(&self) -> serde_json::Value {
        serde_json::json!({"zoom":self.zoom,"x":self.offset.x,"y":self.offset.y})
    }
    pub(super) fn restore(&mut self, data: &serde_json::Value) {
        let read = |name: &str| {
            data[name]
                .as_f64()
                .map(|n| n as f32)
                .filter(|v| v.is_finite())
        };
        self.zoom = read("zoom").map(|z| z.clamp(MIN_ZOOM, MAX_ZOOM));
        self.offset = Vec2::new(read("x").unwrap_or(0.), read("y").unwrap_or(0.)).max(Vec2::ZERO);
    }
    fn scale(&self, size: Vec2) -> f32 {
        self.zoom
            .unwrap_or_else(|| {
                ((self.port.x - 20.) / size.x)
                    .min((self.port.y - 20.) / size.y)
                    .min(1.)
            })
            .max(0.00001)
    }
    fn available(&self, size: Vec2) -> Vec2 {
        let media = size * self.scale(size);
        let mut port = self.port;
        for _ in 0..2 {
            if media.y > port.y {
                port.x = (self.port.x - controls::browser_scroll::WIDTH).max(1.);
            }
            if media.x > port.x {
                port.y = (self.port.y - controls::browser_scroll::WIDTH).max(1.);
            }
        }
        port
    }
    fn origin(&self, size: Vec2) -> Vec2 {
        ((self.available(size) - size * self.scale(size)) * 0.5).max(Vec2::ZERO) - self.offset
    }
    fn clamp(&mut self, size: Vec2) {
        let limit = (size * self.scale(size) - self.available(size)).max(Vec2::ZERO);
        self.offset = self.offset.max(Vec2::ZERO).min(limit);
    }
    fn change(&mut self, zoom: Option<f32>, anchor: Vec2) {
        if let Some(size) = self.asset.size() {
            let centered = anchor == self.port * 0.5;
            let focus = if centered {
                self.available(size) * 0.5
            } else {
                anchor
            };
            let pixel = (focus - self.origin(size)) / self.scale(size);
            self.zoom = zoom.map(|z| z.clamp(MIN_ZOOM, MAX_ZOOM));
            let focus = if centered {
                self.available(size) * 0.5
            } else {
                anchor
            };
            self.offset = pixel * self.scale(size) - focus;
            self.clamp(size);
        }
    }
    fn step(&mut self, increase: bool, anchor: Vec2) {
        if let Some(size) = self.asset.size() {
            self.change(Some(step(self.scale(size), increase)), anchor);
        }
    }
}

const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 20.;
fn step(scale: f32, increase: bool) -> f32 {
    const STEPS: &[f32] = &[
        0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1., 1.5, 2., 3., 5., 7., 10., 15., 20.,
    ];
    if increase {
        STEPS
            .iter()
            .copied()
            .find(|z| *z > scale + 0.0001)
            .unwrap_or(MAX_ZOOM)
    } else {
        STEPS
            .iter()
            .rev()
            .copied()
            .find(|z| *z < scale - 0.0001)
            .unwrap_or(MIN_ZOOM)
    }
}
fn bytes_label(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes}B");
    }
    let mut n = bytes as f64;
    for unit in ["KB", "MB", "GB", "TB"] {
        n /= 1024.;
        if n < 1024. || unit == "TB" {
            return format!("{n:.2}{unit}");
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reports_binary_sizes_and_zoom_levels() {
        assert_eq!(bytes_label(14), "14B");
        assert_eq!(bytes_label(1768), "1.73KB");
        assert_eq!(bytes_label(3 * 1024 * 1024), "3.00MB");
        assert_eq!(step(777. / 1024., true), 0.8);
        assert_eq!(step(0.8, true), 0.9);
        assert_eq!(step(0.8, false), 0.7);
        assert_eq!(step(20., true), 20.);
        assert_eq!(step(0.1, false), 0.1);
    }
}
#[cfg(test)]
mod view_tests {
    use super::*;
    #[test]
    fn fit_and_next_zoom_preserve_the_center_including_the_scroll_tracks() {
        let path = Path::new("sample.svg");
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"/>"#;
        let mut view = ImageView::open(path, Some(svg));
        view.asset.loaded = Arc::new(OnceLock::from(decode::load(path, Some(svg.as_bytes()))));
        view.port = Vec2::new(786., 777.);
        let size = view.asset.size().unwrap();
        assert_eq!(view.scale(size), 757. / 1024.);
        view.step(true, view.port * 0.5);
        assert_eq!(view.scale(size), 0.8);
        assert_eq!(view.available(size), Vec2::new(771., 762.));
        assert!((view.origin(size) + size * 0.4 - view.available(size) * 0.5).length() < 0.01);
        let mut restored = view.clone();
        restored.change(None, restored.port * 0.5);
        assert_eq!(restored.offset, Vec2::ZERO);
        assert_ne!(restored.zoom, view.zoom);
        restored.restore(&view.session());
        assert_eq!(restored.offset, view.offset);
        assert_eq!(restored.zoom, view.zoom);
    }

    #[test]
    fn invalid_image_never_replaces_binary_bytes_with_a_message() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("broken.PNG");
        fs::write(&path, b"\x89PNG\r\n\x1a\nbroken").unwrap();
        let mut tab = EditorTab::file(path.clone());
        assert!(tab.image.is_some());
        tab.image_editor(false);
        assert!(!tab.dirty() && !tab.editable());
        assert!(tab.content.contains("binary"));
        tab.image_editor(true);
        assert!(tab.content.is_empty() && !tab.dirty() && !tab.editable());
        assert_eq!(fs::read(path).unwrap(), b"\x89PNG\r\n\x1a\nbroken");
    }
    #[test]
    fn svg_source_and_preview_keep_the_same_unsaved_document() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("types.svg");
        fs::write(&path, "<svg/>").unwrap();
        let mut tab = EditorTab::file(path);
        tab.image_editor(false);
        assert!(tab.editable());
        tab.content = "<svg width=\"112\" height=\"300\"/>".into();
        tab.image_editor(true);
        assert_eq!(
            tab.image.as_ref().unwrap().source.as_ref(),
            Some(&tab.content)
        );
        tab.image_editor(false);
        assert!(tab.dirty());
        assert_eq!(tab.saved, "<svg/>");
    }
}

#[test]
fn embedded_animation_budget_returns_space_when_an_image_closes() {
    let budget = ImageBudget::default();
    let held = budget.reserve(ImageBudget::PIXELS - 1).unwrap();
    assert!(budget.clone().reserve(2).is_err());
    let one = budget.reserve(1).unwrap();
    drop(held);
    assert!(budget.reserve(ImageBudget::PIXELS).is_err());
    drop(one);
    assert!(budget.reserve(ImageBudget::PIXELS).is_ok());
}
