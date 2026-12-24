//! Turn the extension's actual contribution points into browsable tables.
use super::view::rect;
use super::*;
use controls::{label, scrollbar};

pub(super) struct Section {
    title: &'static str,
    headers: Vec<&'static str>,
    rows: Vec<Vec<String>>,
}
fn cell(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Array(v) => v.iter().map(cell).collect::<Vec<_>>().join(", "),
        Value::Object(o) if o.contains_key("value") => cell(&o["value"]),
        _ => value.to_string(),
    }
}
fn group(v: &Value) -> &[Value] {
    match v {
        Value::Array(items) => items,
        Value::Object(_) => std::slice::from_ref(v),
        _ => &[],
    }
}

fn sections(manifest: &Value) -> Vec<Section> {
    let contributions = &manifest["contributes"];
    let mut sections = vec![];
    let mut add = |title, headers, rows: Vec<Vec<String>>| {
        if !rows.is_empty() {
            sections.push(Section {
                title,
                headers,
                rows,
            });
        }
    };
    let bindings = group(&contributions["keybindings"]);
    let platform = if cfg!(windows) {
        "win"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let shortcut = |binding: &Value| cell(binding.get(platform).unwrap_or(&binding["key"]));
    let mut keys = HashMap::<String, String>::new();
    for b in bindings {
        keys.insert(cell(&b["command"]), shortcut(b));
    }
    let mut contexts = HashMap::<String, Vec<String>>::new();
    if let Some(menus) = contributions["menus"].as_object() {
        for (name, items) in menus {
            for item in group(items) {
                if let Some(id) = item["command"].as_str() {
                    contexts
                        .entry(id.to_owned())
                        .or_default()
                        .push(name.to_owned())
                }
            }
        }
    }
    add(
        "Commands",
        vec!["ID", "Title", "Keyboard Shortcuts", "Menu Contexts"],
        group(&contributions["commands"])
            .iter()
            .map(|c| {
                let id = cell(&c["command"]);
                let key = keys.get(&id).cloned().unwrap_or_default();
                let mut menus = contexts.get(&id).cloned().unwrap_or_default();
                if !menus.iter().any(|s| s == "commandPalette") {
                    menus.insert(0, "commandPalette".to_owned());
                }
                vec![id, cell(&c["title"]), key, menus.join(", ")]
            })
            .collect(),
    );
    if contributions["commands"].is_null() {
        add(
            "Keybindings",
            vec!["Command", "Key", "When"],
            bindings
                .iter()
                .map(|b| vec![cell(&b["command"]), shortcut(b), cell(&b["when"])])
                .collect(),
        )
    }
    add(
        "Programming Languages",
        vec!["ID", "Name", "File Extensions"],
        group(&contributions["languages"])
            .iter()
            .map(|l| vec![cell(&l["id"]), cell(&l["aliases"]), cell(&l["extensions"])])
            .collect(),
    );
    let mut settings = Vec::new();
    for section in group(&contributions["configuration"]) {
        if let Some(props) = section["properties"].as_object() {
            for (id, p) in props {
                settings.push(vec![
                    id.clone(),
                    cell(p.get("description").unwrap_or(&p["markdownDescription"])),
                    cell(&p["default"]),
                ]);
            }
        }
    }
    add(
        "Settings",
        vec!["Setting", "Description", "Default"],
        settings,
    );
    for (key, title, headers, fields) in [
        (
            "themes",
            "Color Themes",
            ["Name", "Base Theme", "Path"],
            ["label", "uiTheme", "path"],
        ),
        (
            "iconThemes",
            "File Icon Themes",
            ["Name", "ID", "Path"],
            ["label", "id", "path"],
        ),
        (
            "debuggers",
            "Debuggers",
            ["Name", "Type", "Languages"],
            ["label", "type", "languages"],
        ),
        (
            "grammars",
            "Grammars",
            ["Language", "Scope", "Path"],
            ["language", "scopeName", "path"],
        ),
        (
            "taskDefinitions",
            "Task Definitions",
            ["Type", "Required", "Properties"],
            ["type", "required", "properties"],
        ),
        (
            "viewsContainers",
            "View Containers",
            ["ID", "Title", "Icon"],
            ["id", "title", "icon"],
        ),
    ] {
        let rows = group(&contributions[key])
            .iter()
            .map(|row| fields.map(|field| cell(&row[field])).to_vec())
            .filter(|row| row.iter().any(|s| !s.is_empty()))
            .collect();
        add(title, headers.to_vec(), rows);
    }
    for (key, title) in [
        ("extensionDependencies", "Dependencies"),
        ("extensionPack", "Extension Pack"),
    ] {
        add(
            title,
            vec!["Extension ID"],
            group(&manifest[key])
                .iter()
                .map(|c| vec![cell(c)])
                .collect(),
        );
    }
    sections
}
impl Editor {
    pub(super) fn features(&mut self, ui: &mut Ui, body: Rect, info: &detail::Info) {
        let groups = self
            .feature_cache
            .get_or_insert_with(|| Arc::new(sections(&info.manifest)))
            .clone();
        let p = ui.painter().with_clip_rect(body.intersect(ui.clip_rect()));
        if groups.is_empty() {
            label(
                &p,
                rect(body.left() + 20., body.top() + 18., body.width() - 32., 28.),
                "No feature contributions.",
                font(13.),
                FG_DIM(),
            );
            return;
        }
        if self.feature.is_empty() {
            self.feature = groups[0].title.into();
        }
        let nav = if body.width() > 548. {
            183.
        } else {
            (body.width() * 0.3).clamp(45., 133.)
        };
        let side = rect(
            body.left() + 24.,
            body.top() + 14.,
            nav,
            body.height() - 24.,
        );
        if !side.is_positive() {
            return;
        }
        if ui.rect_contains_pointer(side) {
            self.nav_offset -= ui.input(|i| i.smooth_scroll_delta.y)
        }
        let full = groups.len() as f32 * 22.;
        self.nav_offset = self.nav_offset.clamp(0., (full - side.height()).max(0.));
        for (i, group) in groups.iter().enumerate() {
            let r = rect(
                side.left(),
                side.top() + 22. * i as f32 - self.nav_offset,
                nav,
                22.,
            );
            if !side.intersects(r) {
                continue;
            }
            let resp = ui.interact(
                r.intersect(side),
                ui.scope_id().with(("ext-feature", i)),
                Sense::click(),
            );
            if resp.clicked() {
                self.feature = group.title.into();
                self.offset = 0.;
            }
            let active = self.feature == group.title;
            if active || resp.hovered() {
                p.rect_filled(
                    r,
                    4,
                    if active {
                        mix(ACTIVE(), HOVER(), 0.5)
                    } else {
                        HOVER()
                    },
                );
            }
            label(
                &p,
                r.shrink2(Vec2::new(10., 0.)),
                group.title,
                font(13.),
                if active { FG_BRIGHT() } else { FG() },
            );
        }
        p.rect_filled(
            rect(side.right(), side.top(), 1., side.height()),
            0,
            BORDER(),
        );
        scrollbar(
            ui,
            ui.scope_id().with("ext-feature-nav"),
            side,
            full,
            &mut self.nav_offset,
        );
        let group = groups
            .iter()
            .find(|s| s.title == self.feature)
            .unwrap_or(&groups[0]);
        let port = Rect::from_min_max(side.right_top() + Vec2::X * 24., body.max);
        if !port.is_positive() {
            return;
        }
        let p = p.with_clip_rect(port);
        if ui.rect_contains_pointer(port) {
            self.offset = (self.offset - ui.input(|i| i.smooth_scroll_delta.y)).max(0.);
        }
        let origin = port.top() - self.offset;
        label(
            &p,
            rect(port.left(), origin, port.width(), 39.),
            group.title,
            bold(26.),
            FG(),
        );
        let mut y = origin + 50.;
        let cols = group.headers.len();
        let ratios: &[f32] = match cols {
            4 => &[0.265, 0.215, 0.235, 0.285],
            3 => &[0.3, 0.42, 0.28],
            _ => &[1.],
        };
        let width = (port.width() - 12.).max(1.);
        let header = group
            .headers
            .iter()
            .map(|h| h.to_string())
            .collect::<Vec<_>>();
        for (row, fields) in std::iter::once(&header).chain(&group.rows).enumerate() {
            let mut x = port.left();
            let mut height = if row == 0 { 40_f32 } else { 66. };
            let mut cells = vec![];
            for (i, text) in fields.iter().enumerate() {
                let w = width * ratios[i];
                let code = row > 0 && (i == 0 || i == 3 && cols == 4);
                let key = row > 0 && i == 2 && cols == 4 && !text.is_empty();
                let face = if row == 0 {
                    bold(13.)
                } else if code {
                    mono(12.)
                } else {
                    font(13.)
                };
                let mut job =
                    egui::text::LayoutJob::simple(text.clone(), face, FG(), (w - 10.).max(1.));
                for s in &mut job.sections {
                    s.format.line_height = Some(18.);
                    if code {
                        s.format.background = HOVER();
                        s.format.background_margin = Margin::symmetric(3, 0);
                        s.format.background_corner_radius = CornerRadius::same(2);
                    }
                }
                let g = p.layout_job(job);
                height = height.max(g.size().y + 6.);
                cells.push((x, w, g, key));
                x += w;
            }
            let r = rect(port.left(), y, width, height);
            if r.intersects(port) {
                if row % 2 == 0 {
                    p.rect_filled(r, 0, mix(EDITOR_BG(), FG(), 0.028));
                }
                for (x, w, g, key) in cells {
                    let clip = p.with_clip_rect(rect(x, y, w, height).intersect(port));
                    if key {
                        let combo = g
                            .job
                            .text
                            .split('+')
                            .map(|k| {
                                let mut chars = k.chars();
                                chars.next().map_or_else(String::new, |c| {
                                    c.to_uppercase().collect::<String>() + chars.as_str()
                                })
                            })
                            .collect::<Vec<_>>()
                            .join("+");
                        controls::keycaps(&clip, Pos2::new(x + w - 3., y + 13.), &combo, FG());
                    } else {
                        clip.galley(Pos2::new(x + 4., r.center().y - g.size().y * 0.5), g, FG());
                    }
                }
            }
            y += height;
        }
        scrollbar(
            ui,
            ui.scope_id().with("ext-features"),
            port,
            y - origin + 12.,
            &mut self.offset,
        );
    }
}
