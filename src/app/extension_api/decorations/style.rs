//! Resolve the light/dark and per-range overrides without executing CSS.
use super::*;
use egui::TextFormat;

#[derive(Default)]
pub(super) struct Icons(RefCell<HashMap<(PathBuf, u32), Option<egui::TextureHandle>>>);
impl Icons {
    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }
    fn get(&self, ui: &Ui, root: &Path, v: &Value) -> Option<egui::TextureHandle> {
        let name = Path::new(v.as_str()?);
        let relative = if name.is_absolute() {
            name.strip_prefix(root).ok()?
        } else {
            name
        };
        let path = root.join(relative);
        let size = (editor_line_height() * ui.ctx().pixels_per_point())
            .ceil()
            .clamp(8., 128.) as u32;
        let mut icons = self.0.borrow_mut();
        if icons.len() > 256 {
            return None;
        }
        icons
            .entry((path, size))
            .or_insert_with(|| {
                let file = crate::extensions::resource(root, relative.to_str()?)?;
                if file.metadata().ok()?.len() > 1024 * 1024 {
                    return None;
                }
                let image = media::icon_image(&fs::read(file).ok()?, size).ok()?;
                Some(ui.ctx().load_texture(
                    "editor-decoration",
                    image,
                    egui::TextureOptions::LINEAR,
                ))
            })
            .clone()
    }
}

fn css(value: &str) -> Option<Color32> {
    let color = value.trim().parse::<svgtypes::Color>().ok()?;
    Some(Color32::from_rgba_unmultiplied(
        color.red,
        color.green,
        color.blue,
        color.alpha,
    ))
}
fn color(v: &Value) -> Option<Color32> {
    if let Some(key) = v["id"].as_str() {
        let default = match key {
            "editor.foreground" => EDITOR_FG(),
            "editor.background" => EDITOR_BG(),
            "editorWarning.foreground" | "problemsWarningIcon.foreground" => {
                Color32::from_rgb(204, 167, 0)
            }
            "editorError.foreground" | "errorForeground" | "problemsErrorIcon.foreground" => {
                Color32::from_rgb(248, 81, 73)
            }
            "editorInfo.foreground" | "textLink.foreground" => LINK(),
            "editorCodeLens.foreground" | "disabledForeground" | "descriptionForeground" => {
                FG_DIM()
            }
            _ => FG(),
        };
        Some(themed(key, default))
    } else {
        css(v.as_str()?)
    }
}
fn size(value: &str) -> Option<f32> {
    let value = value.trim();
    let length = |s: &str| s.trim().parse::<f32>().ok().filter(|v| v.is_finite());
    let n = if let Some(n) = value
        .strip_suffix("rem")
        .or_else(|| value.strip_suffix("em"))
    {
        length(n)? * editor_font_size()
    } else if let Some(n) = value.strip_suffix("ch") {
        length(n)? * editor_font_size() * 0.602
    } else if let Some(n) = value.strip_suffix('%') {
        length(n)? * editor_line_height() / 100.
    } else {
        length(value.strip_suffix("px").unwrap_or(value))?
    };
    Some(n.clamp(-2048., 2048.))
}
fn margin(value: &str) -> (f32, f32) {
    let pieces = value
        .split_whitespace()
        .take(4)
        .map(|s| size(s).unwrap_or_default())
        .collect::<Vec<_>>();
    match &pieces[..] {
        [all] => (*all, *all),
        [_, x] | [_, x, _] => (*x, *x),
        [_, right, _, left] => (*left, *right),
        _ => (0., 0.),
    }
}
struct Props<'a>([&'a Value; 4]);
impl<'a> Props<'a> {
    fn new(base: &'a Value, opts: Option<&'a Value>) -> Self {
        let variant = if matches!(theme_kind(), "vs" | "hc-light") {
            "light"
        } else {
            "dark"
        };
        let item = opts.unwrap_or(&Value::Null);
        Self([&item[variant], item, &base[variant], base])
    }
    fn child(&self, key: &str) -> Props<'a> {
        Props(self.0.map(|v| &v[key]))
    }
    fn v(&self, key: &str) -> &'a Value {
        self.0
            .iter()
            .find_map(|v| v.get(key))
            .unwrap_or(&Value::Null)
    }
    fn s(&self, key: &str) -> &'a str {
        self.v(key).as_str().unwrap_or_default()
    }
    fn stroke(&self, name: &str) -> Option<Stroke> {
        let raw = self.s(name);
        let kind = self.s(&format!("{name}Style"));
        if kind == "none"
            || raw == "none"
            || (raw.is_empty() && kind.is_empty() && self.v(&format!("{name}Color")).is_null())
        {
            return None;
        }
        let w = size(self.s(&format!("{name}Width")))
            .or_else(|| raw.split_whitespace().find_map(size))
            .unwrap_or(1.)
            .clamp(0., 10.);
        let color = color(self.v(&format!("{name}Color")))
            .or_else(|| raw.split_whitespace().find_map(css))
            .or_else(|| raw.find("rgb").and_then(|pos| css(&raw[pos..])))
            .unwrap_or_else(EDITOR_FG);
        Some(Stroke::new(w, color))
    }
}

#[derive(Default)]
pub(super) struct Text {
    pub fg: Option<Color32>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    opacity: Option<f32>,
    spacing: Option<f32>,
}
impl Text {
    fn parse(props: &Props<'_>) -> Self {
        let deco = props.s("textDecoration");
        let weight = props.s("fontWeight");
        let italic = props.s("fontStyle");
        Self {
            fg: color(props.v("color")),
            bold: (!weight.is_empty()).then(|| {
                weight.starts_with("bold") || weight.parse::<u32>().is_ok_and(|n| n >= 600)
            }),
            italic: (!italic.is_empty()).then(|| matches!(italic, "italic" | "oblique")),
            underline: (!deco.is_empty()).then(|| deco.contains("underline")),
            strike: (!deco.is_empty()).then(|| deco.contains("line-through")),
            opacity: props
                .s("opacity")
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|x| x.clamp(0., 1.)),
            spacing: size(props.s("letterSpacing")),
        }
    }
    pub fn visible(&self) -> bool {
        self.fg.is_some()
            || self.bold.is_some()
            || self.italic.is_some()
            || self.underline.is_some()
            || self.strike.is_some()
            || self.opacity.is_some()
            || self.spacing.is_some()
    }
    pub fn apply(&self, f: &mut TextFormat) {
        if let Some(c) = self.fg {
            f.color = c;
        }
        if let Some(enabled) = self.bold {
            f.font_id = if enabled {
                editor_mono_bold()
            } else {
                editor_mono()
            };
        }
        if let Some(v) = self.italic {
            f.italics = v;
        }
        if let Some(opacity) = self.opacity {
            f.color = f.color.gamma_multiply(opacity);
        }
        if let Some(px) = self.spacing {
            f.extra_letter_spacing = px.clamp(-2., 32.);
        }
        let stroke = |on: bool| {
            if on {
                Stroke::new(1., f.color)
            } else {
                Stroke::NONE
            }
        };
        if let Some(v) = self.underline {
            f.underline = stroke(v);
        }
        if let Some(v) = self.strike {
            f.strikethrough = stroke(v);
        }
    }
}

pub(super) struct Attachment {
    pub galley: Option<std::sync::Arc<egui::Galley>>,
    pub icon: Option<egui::TextureHandle>,
    pub fill: Option<Color32>,
    pub border: Option<Stroke>,
    pub width: f32,
    pub height: f32,
    pub left: f32,
    right: f32,
}
impl Attachment {
    fn new(ui: &Ui, props: Props<'_>, root: &Path, icons: &Icons) -> Option<Self> {
        let icon = icons.get(ui, root, props.v("contentIconPath"));
        let value = props.s("contentText");
        if icon.is_none() && value.is_empty() {
            return None;
        }
        let mut format = TextFormat {
            font_id: editor_mono(),
            color: EDITOR_FG(),
            ..Default::default()
        };
        Text::parse(&props).apply(&mut format);
        let text = value.replace(['\r', '\t', '\n'], " ");
        let galley = (!text.is_empty()).then(|| {
            ui.fonts_mut(|f| f.layout_job(egui::text::LayoutJob::single_section(text, format)))
        });
        let height = size(props.s("height"))
            .unwrap_or_else(editor_line_height)
            .clamp(1., editor_line_height().max(1.));
        let width = size(props.s("width"))
            .unwrap_or_else(|| galley.as_ref().map_or(height, |g| g.rect.width()))
            .max(0.);
        let (left, right) = margin(props.s("margin"));
        Some(Self {
            galley,
            icon,
            fill: color(props.v("backgroundColor")),
            border: props.stroke("border"),
            width,
            height,
            left,
            right,
        })
    }
    pub fn total(&self) -> f32 {
        (self.left + self.width + self.right)
            .ceil()
            .clamp(0., 8192.)
    }
}
pub(super) struct Style {
    pub text: Text,
    pub fill: Option<Color32>,
    pub border: Option<Stroke>,
    pub outline: Option<Stroke>,
    pub radius: u8,
    pub whole: bool,
    pub overview: Option<Color32>,
    pub lane: u8,
    pub before: Option<Attachment>,
    pub after: Option<Attachment>,
    pub gutter: Option<egui::TextureHandle>,
    pub gutter_size: Option<f32>,
    pub pointer: bool,
}
impl Style {
    pub fn new(ui: &Ui, definition: &Definition, opts: Option<&Value>, icons: &Icons) -> Self {
        let props = Props::new(&definition.options, opts);
        let root = &definition.root;
        Self {
            fill: color(props.v("backgroundColor")),
            text: Text::parse(&props),
            border: props.stroke("border"),
            outline: props.stroke("outline"),
            radius: size(props.s("borderRadius"))
                .unwrap_or_default()
                .clamp(0., 32.) as u8,
            whole: props.v("isWholeLine").as_bool().unwrap_or(false),
            overview: color(props.v("overviewRulerColor")),
            lane: props.v("overviewRulerLane").as_u64().unwrap_or(2).min(7) as u8,
            gutter: icons.get(ui, root, props.v("gutterIconPath")),
            gutter_size: size(props.s("gutterIconSize")),
            pointer: props.s("cursor") == "pointer",
            before: Attachment::new(ui, props.child("before"), root, icons),
            after: Attachment::new(ui, props.child("after"), root, icons),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn css_alpha_margins_and_override_precedence() {
        assert_eq!(
            css("rgba(255,25,33,0.2)"),
            Some(Color32::from_rgba_unmultiplied(255, 25, 33, 51))
        );
        assert_eq!(margin("0 2px 4px 7px"), (7., 2.));
        let base = json!({"after":{"contentText":"test","color":"#cccccc"}});
        let item = json!({"after":{"contentText":"override"}});
        let p = Props::new(&base, Some(&item)).child("after");
        assert_eq!(p.s("contentText"), "override");
        assert_eq!(p.s("color"), "#cccccc");
    }
}
