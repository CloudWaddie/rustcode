//! Cursor-following inspector. Query the same grammar session and theme as
//! the renderer, including extension injections and semantic token overlays.
use super::*;
use controls::{label, text_width};
use egui::{pos2, vec2};

// Match Code's color model, which rounds each luminance before division.
fn contrast(fg: &str, bg: &str) -> f64 {
    let luminance = |hex: &str| {
        let (r, g, b) = irosashi::contrast::parse_hex_color(hex).unwrap_or_default();
        (irosashi::contrast::relative_luminance(r, g, b) * 10000.).round() / 10000.
    };
    let (a, b) = (luminance(fg), luminance(bg));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
fn hex(color: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b())
}

struct Details {
    token: String,
    properties: Vec<(&'static str, String)>,
    scopes: Vec<String>,
    selector: Option<(String, String)>,
    semantic: Option<String>,
}
impl VSCodeClone {
    fn token_details(&self) -> Option<Details> {
        let tab = self.tabs.get(self.active_tab)?;
        if self.inspect_tokens != Some(tab.view_id) {
            return None;
        }
        let ext = Self::syntax_extension_for(tab);
        let snapshot = tab.syntax.current(&tab.content, &ext)?;
        let bytes = snapshot.line_bytes(tab.cursor_line)?;
        let line = &tab.content[bytes.clone()];
        let col = line
            .char_indices()
            .nth(tab.cursor_col)
            .map_or(line.len(), |(b, _)| b);
        let byte = bytes.start + col;
        let item = tab.syntax.inspect(&tab.content, &ext, byte);
        let mut scopes = Vec::new();
        let mut attrs = crate::textmate::Attributes::default();
        let token = if let Some(t) = item {
            scopes = t.scopes;
            attrs = t.attributes;
            &tab.content[t.range]
        } else {
            line
        };
        let semantic = tab
            .path
            .as_ref()
            .filter(|path| {
                self.custom_setting(
                    "editor.semanticHighlighting.enabled",
                    semantic_highlighting().unwrap_or(true),
                ) && self
                    .lsp_versions
                    .get(*path)
                    .is_some_and(|(_, hash)| self.lsp_semantic_requested.get(*path) == Some(hash))
            })
            .and_then(|p| self.lsp_semantic_tokens.get(p))
            .and_then(|tokens| {
                let pos = line[..col].encode_utf16().count();
                let index = tokens
                    .partition_point(|(row, start, _, _)| (*row, *start) <= (tab.cursor_line, pos))
                    .checked_sub(1)?;
                let (row, start, len, kind) = tokens.get(index)?;
                (*row == tab.cursor_line && pos < start.saturating_add(*len)).then(|| kind.clone())
            });
        let standard = if attrs.comment {
            "Comment"
        } else if scopes
            .iter()
            .any(|s| s.starts_with("string.regexp") || s.starts_with("regexp."))
        {
            "RegEx"
        } else if attrs.literal {
            "String"
        } else {
            "Other"
        };
        let token_fg = attrs.fg.unwrap_or_else(EDITOR_FG);
        let fg = hex(semantic
            .as_deref()
            .map(semantic_token_color)
            .unwrap_or(token_fg));
        let bg = hex(attrs.bg.unwrap_or_else(EDITOR_BG));
        let ratio = contrast(&fg, &bg);
        let mut properties = vec![
            (
                "language",
                picker::language_id(&Self::language_for(tab)).unwrap_or_else(|| "plaintext".into()),
            ),
            ("standard token type", standard.to_owned()),
            ("foreground", fg),
            ("background", bg),
            ("contrast ratio", format!("{ratio:.2}")),
        ];
        let flags = attrs.font;
        if !flags.is_empty() {
            let names = [
                ("italic", flags.is_italic()),
                ("bold", flags.is_bold()),
                ("underline", flags.is_underline()),
                ("strikethrough", flags.is_strikethrough()),
            ];
            properties.push((
                "font style",
                names
                    .into_iter()
                    .filter_map(|(name, enabled)| enabled.then_some(name))
                    .collect::<Vec<_>>()
                    .join(" "),
            ));
        }
        let selector = crate::theme::textmate_rule(&scopes, token_fg);
        scopes.reverse();
        Some(Details {
            token: token.into(),
            properties,
            scopes,
            selector,
            semantic,
        })
    }

    pub(super) fn draw_token_inspector(&self, ui: &Ui, root: Rect) {
        if self.inspect_tokens.is_none() || self.command_palette {
            return;
        }
        let Some(anchor) = self.editor_cursor_pos.filter(|p| root.contains(*p)) else {
            return;
        };
        let Some(details) = self.token_details() else {
            return;
        };
        details.paint(ui, root, anchor);
    }
}

impl Details {
    fn paint(&self, ui: &Ui, root: Rect, anchor: Pos2) {
        let p = ui.painter();
        let fg = themed("editorHoverWidget.foreground", EDITOR_FG());
        let border = themed("editorHoverWidget.border", BORDER());
        let fill = themed("editorHoverWidget.background", PANEL_ALT());
        let token = self
            .token
            .chars()
            .take(64)
            .map(|c| match c {
                ' ' => '·',
                '\t' => '→',
                c => c,
            })
            .collect::<String>();
        let count = self.token.encode_utf16().count();
        let subtitle = format!("{count} {}", if count == 1 { "char" } else { "chars" });
        let left = 177f32.min(root.width() * 0.42);
        let mut rows = Vec::new();
        let mut y = 62f32;
        let mut rules = vec![y];
        y += 18.;
        for (key, value) in &self.properties {
            rows.push((*key, value.clone(), y));
            y += 22.;
        }
        if let Some(semantic) = &self.semantic {
            rules.push(y - 2.);
            y += 15.;
            rows.push(("semantic token type", semantic.clone(), y));
            y += 22.;
        }
        rules.push(y - 2.);
        y += 15.;
        for (n, scope) in self.scopes.iter().take(30).enumerate() {
            rows.push((
                if n == 0 { "textmate scopes" } else { "" },
                scope.clone(),
                y,
            ));
            y += 15.;
        }
        if self.scopes.is_empty() {
            rows.push(("textmate scopes", "No grammar".into(), y));
            y += 15.;
        }
        y += 4.;
        let mut max_width = rows
            .iter()
            .map(|(_, value, _)| text_width(p, value, mono(13.)))
            .fold(0., f32::max);
        if let Some((selector, settings)) = &self.selector {
            rows.push(("foreground", selector.clone(), y));
            y += 19.;
            max_width = max_width
                .max(text_width(p, selector, mono(13.)))
                .max(text_width(p, settings, mono(13.)));
            let limit = (root.width() - left - 32.).clamp(80., 343.);
            let mut current = String::new();
            for word in settings.split_whitespace().take(60) {
                let word = word.chars().take(120).collect::<String>();
                if !current.is_empty()
                    && text_width(p, &format!("{current} {word}"), mono(13.)) > limit
                {
                    rows.push(("", std::mem::take(&mut current), y));
                    y += 19.;
                }
                if !current.is_empty() {
                    current.push(' ');
                }
                current.push_str(&word);
            }
            if !current.is_empty() {
                rows.push(("", current, y));
                y += 19.;
            }
        } else {
            rows.push(("foreground", "No theme selector".into(), y));
            y += 22.;
        }
        let width = (max_width + left + 21.)
            .max(text_width(p, &token, mono_bold(19.5)) + 107.)
            .clamp(324., 541.)
            .min((root.width() - 16.).max(1.));
        let height = (y + 8.).min((root.height() - 16.).max(1.));
        let x = anchor
            .x
            .min(root.right() - width - 8.)
            .max(root.left() + 8.);
        let bottom = anchor.y + editor_line_height();
        let top = if bottom + height <= root.bottom() - 8. {
            bottom
        } else if anchor.y - height > root.top() + 8. {
            anchor.y - height
        } else {
            root.bottom() - height - 8.
        };
        let rect = Rect::from_min_size(pos2(x.round(), top.round()), vec2(width, height));
        p.rect_filled(rect, 0, fill);
        p.rect_stroke(rect, 0, Stroke::new(1., border), StrokeKind::Inside);
        let p = p.with_clip_rect(rect.shrink(2.));
        let x = rect.left();
        let y = rect.top();
        label(
            &p,
            Rect::from_min_size(pos2(x + 11., y + 14.), vec2((width - 116.).max(1.), 43.)),
            &token,
            mono_bold(19.5),
            fg,
        );
        p.text(
            pos2(rect.right() - 11., y + 35.),
            Align2::RIGHT_CENTER,
            subtitle,
            mono(11.7),
            fg,
        );
        for offset in rules {
            p.hline(
                (x + 11.)..=(rect.right() - 11.),
                y + offset + 0.5,
                Stroke::new(1., border),
            );
        }
        for (key, value, offset) in rows {
            let row = |start: f32, w: f32| {
                Rect::from_min_size(pos2(x + start, y + offset - 10.), vec2(w.max(1.), 20.))
            };
            if !key.is_empty() {
                label(&p, row(14., left - 20.), key, font(13.), fg);
            }
            label(&p, row(left, width - left - 10.), &value, mono(13.), fg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contrast_in_the_inspector_uses_rounded_relative_luminance() {
        assert_eq!(format!("{:.2}", contrast("#F836B0", "#121314")), "5.45");
        assert_eq!(format!("{:.2}", contrast("#BBBEBF", "#121314")), "9.96");
        assert_eq!(contrast("#ffffff", "#000000"), 21.);
    }
}
