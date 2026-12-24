//! Decode off the UI thread. Files are bounded before allocating the output or
//! expanding animation frames. SVG never resolves external files or URLs.
use super::*;
use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
use image::metadata::LoopCount;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::io::{Cursor, Read};

const MAX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_PIXELS: u64 = 32 * 1024 * 1024;
const MAX_SVG: u64 = 8 * 1024 * 1024;

type Result<T> = std::result::Result<T, String>;

pub(super) struct Frame {
    pub pixels: Arc<egui::ColorImage>,
    /// Elapsed milliseconds at the end of this frame.
    pub end: u64,
}
pub(super) struct Decoded {
    pub frames: Vec<Frame>,
    pub loops: Option<u32>,
    pub(super) reservation: Option<Reservation>,
}

impl Decoded {
    pub fn size(&self) -> Vec2 {
        let [w, h] = self.frames[0].pixels.resolution();
        Vec2::new(w as f32, h as f32)
    }
    pub fn frame_at(&self, millis: u64) -> (usize, Option<Duration>) {
        let end = self.frames.len() - 1;
        let period = self.frames[end].end;
        if end == 0
            || period == 0
            || self
                .loops
                .is_some_and(|count| millis / period >= u64::from(count))
        {
            return (end, None);
        }
        let t = millis % period;
        let i = self.frames.partition_point(|f| f.end <= t);
        (i, Some(Duration::from_millis(self.frames[i].end - t)))
    }
    fn single(pixels: egui::ColorImage) -> Self {
        Self {
            frames: vec![Frame {
                pixels: Arc::new(pixels),
                end: 0,
            }],
            loops: Some(1),
            reservation: None,
        }
    }
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    limits.max_alloc = Some(MAX_BYTES * 2);
    limits
}
fn check_size((w, h): (u32, u32)) -> Result<u64> {
    let pixels = u64::from(w) * u64::from(h);
    if pixels == 0 || pixels > MAX_PIXELS || w > 32768 || h > 32768 {
        return Err(format!("Cannot preview an image of {w} by {h} pixels."));
    }
    Ok(pixels)
}
fn rgba(pixels: image::RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    )
}

fn still(mut decoder: impl ImageDecoder) -> Result<Decoded> {
    check_size(decoder.dimensions())?;
    decoder.set_limits(limits()).map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().ok();
    let mut decoded = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    if let Some(orientation) = orientation {
        decoded.apply_orientation(orientation);
    }
    Ok(Decoded::single(rgba(decoded.into_rgba8())))
}

fn animation<'a>(decoder: impl AnimationDecoder<'a>, size: (u32, u32)) -> Result<Decoded> {
    let pixels = check_size(size)?;
    let loops = match decoder.loop_count() {
        LoopCount::Infinite => None,
        LoopCount::Finite(n) => Some(n.get()),
    };
    let mut frames = Vec::new();
    let mut end = 0;
    let max_frames = (MAX_PIXELS / pixels).clamp(1, 2048) as usize;
    for frame in decoder.into_frames().take(max_frames + 1) {
        if frames.len() == max_frames {
            // Keep one still instead of looping a truncated sequence.
            frames.truncate(1);
            break;
        }
        let frame = frame.map_err(|e| e.to_string())?;
        if frame.buffer().dimensions() != size {
            return Err("Invalid animation dimensions.".into());
        }
        let (n, d) = frame.delay().numer_denom_ms();
        let ms = u64::from(n) / u64::from(d.max(1));
        end += if ms < 11 { 100 } else { ms };
        frames.push(Frame {
            pixels: Arc::new(rgba(frame.into_buffer())),
            end,
        });
    }
    if frames.is_empty() {
        return Err("Empty animation.".into());
    }
    Ok(Decoded {
        frames,
        loops,
        reservation: None,
    })
}

fn svg(data: &[u8]) -> Result<Decoded> {
    render_svg(data, None)
}
fn render_svg(data: &[u8], thumbnail: Option<u32>) -> Result<Decoded> {
    use resvg::{tiny_skia, usvg};
    let mut opts = usvg::Options {
        font_family: "DejaVu Sans".into(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(|_, _, _| None),
        },
        ..Default::default()
    };
    let text = std::str::from_utf8(data).map_err(|e| e.to_string())?;
    if text.contains("<text") {
        for font in [
            include_bytes!("../../../assets/DejaVuSans.ttf").as_slice(),
            include_bytes!("../../../assets/DejaVuSans-Bold.ttf").as_slice(),
            include_bytes!("../../../assets/DejaVuSansMono.ttf").as_slice(),
        ] {
            opts.fontdb_mut().load_font_data(font.to_vec());
        }
        opts.fontdb_mut().set_sans_serif_family("DejaVu Sans");
        opts.fontdb_mut().set_monospace_family("DejaVu Sans Mono");
    }
    let tree = usvg::Tree::from_str(text, &opts).map_err(|e| e.to_string())?;
    let size = tree.size().to_int_size();
    let (w, h) = (size.width(), size.height());
    let scale = thumbnail.map_or(1., |n| n as f32 / w.max(h).max(1) as f32);
    let w = (w as f32 * scale).round().max(1.) as u32;
    let h = (h as f32 * scale).round().max(1.) as u32;
    check_size((w, h))?;
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("Invalid SVG size.")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Ok(Decoded::single(egui::ColorImage::from_rgba_premultiplied(
        [w as usize, h as usize],
        pixmap.data(),
    )))
}

pub(in crate::app) fn icon_image(data: &[u8], size: u32) -> Result<egui::ColorImage> {
    if std::str::from_utf8(data).is_ok_and(|s| s.contains("<svg")) {
        return Ok((*render_svg(data, Some(size))?.frames[0].pixels).clone());
    }
    thumbnail(data).map(|image| (*image).clone())
}

pub(in crate::app) fn thumbnail(data: &[u8]) -> Result<Arc<egui::ColorImage>> {
    if std::str::from_utf8(data).is_ok_and(|s| s.contains("<svg")) {
        return Ok(render_svg(data, Some(128))?.frames[0].pixels.clone());
    }
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limit = limits();
    limit.max_alloc = Some(64 * 1024 * 1024);
    limit.max_image_width = Some(4096);
    limit.max_image_height = Some(4096);
    reader.limits(limit);
    let img = reader.decode().map_err(|e| e.to_string())?;
    let img = if img.width().max(img.height()) > 128 {
        img.thumbnail(128, 128)
    } else {
        img
    };
    Ok(Arc::new(rgba(img.into_rgba8())))
}
fn raster(data: &[u8]) -> Result<Decoded> {
    let input = Cursor::new(data);
    match image::guess_format(data).map_err(|e| e.to_string())? {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(input).map_err(|e| e.to_string())?;
            decoder.set_limits(limits()).map_err(|e| e.to_string())?;
            let size = decoder.dimensions();
            animation(decoder, size)
        }
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(input).map_err(|e| e.to_string())?;
            decoder.set_limits(limits()).map_err(|e| e.to_string())?;
            if decoder.has_animation() {
                let size = decoder.dimensions();
                animation(decoder, size)
            } else {
                still(decoder)
            }
        }
        ImageFormat::Png => {
            let decoder = PngDecoder::with_limits(input, limits()).map_err(|e| e.to_string())?;
            if decoder.is_apng().map_err(|e| e.to_string())? {
                let size = decoder.dimensions();
                check_size(size)?;
                animation(decoder.apng().map_err(|e| e.to_string())?, size)
            } else {
                still(decoder)
            }
        }
        format => {
            let mut reader = ImageReader::with_format(input, format);
            reader.limits(limits());
            still(reader.into_decoder().map_err(|e| e.to_string())?)
        }
    }
}

pub(super) fn load(path: &Path, source: Option<&str>) -> Result<Decoded> {
    let vector = is_svg(path);
    let limit = if vector { MAX_SVG } else { MAX_BYTES };
    let mut data = Vec::new();
    let bytes = if let Some(text) = source {
        text.as_bytes()
    } else {
        let file = fs::File::open(path).map_err(|e| e.to_string())?;
        let metadata = file.metadata().map_err(|e| e.to_string())?;
        if !metadata.is_file() || metadata.len() > limit {
            return Err("Image is too large or is not a regular file.".into());
        }
        file.take(limit + 1)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        &data
    };
    if bytes.len() as u64 > limit {
        return Err("Image is too large.".into());
    }
    if vector { svg(bytes) } else { raster(bytes) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn honors_orientation_limits_and_bad_headers() {
        assert!(raster(b"\x89PNG\r\n\x1a\nbroken").is_err());
        assert!(check_size((0, 200)).is_err());
        assert!(check_size((u32::MAX, u32::MAX)).is_err());
        let icon = raster(CODE_ICON_PNG).unwrap();
        assert_eq!(icon.size(), Vec2::splat(32.));
        assert_eq!(icon.frame_at(400), (0, None));
    }
    #[test]
    fn renders_svg_without_loading_references() {
        let doc=br#"<svg xmlns="http://www.w3.org/2000/svg" width="29" height="30"><image width="29" height="30" href="assets/code.png"/><circle cx="8" cy="8" r="4" fill="red"/></svg>"#;
        let img = svg(doc).unwrap();
        assert_eq!(img.size(), Vec2::new(29., 30.));
        let pixels = &img.frames[0].pixels;
        assert_eq!(pixels[(8, 8)], Color32::RED);
        assert_eq!(pixels[(20, 20)], Color32::TRANSPARENT);
    }
    #[test]
    fn gif_timing_uses_cumulative_delays_and_loop_count() {
        use image::codecs::gif::{GifEncoder, Repeat};
        let mut data = vec![];
        {
            let mut encoder = GifEncoder::new(&mut data);
            encoder.set_repeat(Repeat::Finite(2)).unwrap();
            for (c, delay) in [([245, 0, 0, 255], 30), ([0, 200, 0, 255], 100)] {
                encoder
                    .encode_frame(image::Frame::from_parts(
                        image::RgbaImage::from_pixel(3, 3, image::Rgba(c)),
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(delay, 1),
                    ))
                    .unwrap();
            }
        }
        let img = raster(&data).unwrap();
        assert_eq!(img.frames.len(), 2);
        assert_eq!(img.frame_at(29), (0, Some(Duration::from_millis(1))));
        assert_eq!(img.frame_at(30), (1, Some(Duration::from_millis(100))));
        assert_eq!(img.frame_at(130).0, 0);
        assert_eq!(img.frame_at(420), (1, None));
    }
}
