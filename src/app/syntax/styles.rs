use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Text,
    Keyword,
    Declaration,
    Control,
    Type,
    Function,
    Builtin,
    Variable,
    Constant,
    Parameter,
    Property,
    Operator,
    Comment,
    String,
    StringKey,
    Number,
    Escape,
    Regex,
    Tag,
    TagDelimiter,
    Attribute,
    Selector,
    Value,
    Invalid,
    Bracket(usize),
}

pub(super) struct ColorScheme {
    palette: Palette,
    dark_2026: bool,
    light_2026: bool,
}

impl ColorScheme {
    pub fn new(palette: Palette) -> Self {
        Self {
            palette,
            dark_2026: palette == THEME_2026_DARK,
            light_2026: palette == THEME_2026_LIGHT,
        }
    }

    pub fn get(&self, role: Role) -> Color32 {
        use Role::*;
        let p = &self.palette;
        let rgb = Color32::from_rgb;
        let modern = |dark, light, other| {
            if self.dark_2026 {
                dark
            } else if self.light_2026 {
                light
            } else {
                other
            }
        };
        match role {
            Text => p.editor_fg,
            Declaration => modern(rgb(255, 123, 114), p.syn_keyword, p.syn_keyword),
            Keyword => modern(p.syn_keyword, rgb(0, 0, 255), p.syn_keyword),
            Control => modern(rgb(197, 134, 192), p.syn_control, p.syn_control),
            Type => modern(p.syn_type, rgb(38, 127, 153), p.syn_type),
            Function => p.syn_function,
            Builtin => modern(rgb(220, 220, 170), rgb(121, 94, 38), p.syn_function),
            Constant => modern(rgb(121, 192, 255), rgb(5, 80, 174), p.syn_number),
            Parameter => modern(rgb(255, 166, 87), rgb(149, 56, 0), p.syn_property),
            Property | Attribute => modern(p.syn_property, rgb(0, 16, 128), p.syn_property),
            Operator => modern(p.syn_operator, rgb(0, 0, 0), p.syn_operator),
            Variable => modern(p.syn_variable, rgb(36, 41, 47), p.syn_variable),
            Comment => p.syn_comment,
            String => p.syn_string,
            StringKey | Tag => modern(rgb(126, 231, 135), rgb(17, 99, 41), p.syn_property),
            Number => modern(rgb(181, 206, 168), rgb(9, 134, 88), p.syn_number),
            Escape | Selector => modern(rgb(215, 186, 125), rgb(128, 0, 0), p.syn_bracket),
            Regex => modern(rgb(209, 105, 105), rgb(129, 31, 63), p.syn_string),
            TagDelimiter => modern(rgb(128, 128, 128), rgb(128, 128, 128), p.fg_dim),
            Value => modern(rgb(206, 145, 120), rgb(163, 21, 21), p.syn_string),
            Invalid => p.error,
            Bracket(index) => {
                (if p.editor_bg.r() > 140 {
                    [rgb(4, 49, 250), rgb(49, 144, 51), rgb(123, 56, 188)]
                } else {
                    [rgb(255, 215, 0), rgb(218, 112, 214), rgb(23, 159, 255)]
                })[index]
            }
        }
    }
}
