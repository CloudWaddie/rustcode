use egui::Color32;



pub struct WorkbenchTheme {
    pub status_bar_background: Color32,
    pub status_bar_foreground: Color32,
    pub status_bar_debugging_background: Color32,
    pub status_bar_item_hover_background: Color32,
    pub editor_background: Color32,
    pub editor_foreground: Color32,
    pub side_bar_background: Color32,
    pub activity_bar_background: Color32,
    pub panel_background: Color32,
    pub title_bar_active_background: Color32,
    pub border: Color32,
    pub accent: Color32,
}

pub const WORKBENCH_2026_DARK: WorkbenchTheme = WorkbenchTheme {
    status_bar_background: Color32::from_rgb(0x19, 0x1a, 0x1b),
    status_bar_foreground: Color32::from_rgb(0xbf, 0xbf, 0xbf),
    status_bar_debugging_background: Color32::from_rgb(0x39, 0x94, 0xbc),
    status_bar_item_hover_background: Color32::from_rgb(0x24, 0x25, 0x26),
    editor_background: Color32::from_rgb(0x12, 0x13, 0x14),
    editor_foreground: Color32::from_rgb(0xbb, 0xbe, 0xbf),
    side_bar_background: Color32::from_rgb(0x19, 0x1a, 0x1b),
    activity_bar_background: Color32::from_rgb(0x19, 0x1a, 0x1b),
    panel_background: Color32::from_rgb(0x19, 0x1a, 0x1b),
    title_bar_active_background: Color32::from_rgb(0x19, 0x1a, 0x1b),
    border: Color32::from_rgb(0x2a, 0x2b, 0x2c),
    accent: Color32::from_rgb(0x39, 0x94, 0xbc),
};

pub const STATUS_BAR_HEIGHT: f32 = 22.0;
pub const STATUS_BAR_FLOATING_BOTTOM_PADDING: f32 = 6.0;

pub const TITLE_H: f32 = 35.0;
pub const INFO_H: f32 = 26.0;
pub const STATUS_H: f32 = STATUS_BAR_HEIGHT + STATUS_BAR_FLOATING_BOTTOM_PADDING;
pub const ACTIVITY_W: f32 = 48.0;
pub const SIDEBAR_W: f32 = 300.0;
pub const CHAT_W: f32 = 300.0;
pub const TAB_H: f32 = 33.0;
pub const CRUMB_H: f32 = 22.0;
pub const LINE_H: f32 = 19.0;
pub const FLOATING_PANEL_MARGIN: f32 = 4.0;
pub const FLOATING_PANEL_RADIUS: u8 = 8;

use std::sync::{LazyLock, RwLock};

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub fg: Color32,
    pub fg_dim: Color32,
    pub fg_disabled: Color32,
    pub fg_bright: Color32,
    pub bg: Color32,
    pub editor_bg: Color32,
    pub panel_alt: Color32,
    pub hover: Color32,
    pub welcome_card: Color32,
    pub active: Color32,
    pub border: Color32,
    pub input_border: Color32,
    pub accent: Color32,
    pub button: Color32,
    pub button_hover: Color32,
    pub badge: Color32,
    pub link: Color32,
    pub selection: Color32,
    pub line_highlight: Color32,
    pub editor_fg: Color32,
    pub error: Color32,
    pub warning: Color32,
    pub success: Color32,
    pub syn_keyword: Color32,
    pub syn_string: Color32,
    pub syn_comment: Color32,
    pub syn_type: Color32,
    pub syn_function: Color32,
    pub syn_number: Color32,
    pub syn_variable: Color32,
    pub syn_operator: Color32,
    pub syn_property: Color32,
    pub syn_control: Color32,
    pub syn_bracket: Color32,
    pub syn_md_heading: Color32,
}
    pub const THEME_2026_DARK: Palette = Palette {
        fg: Color32::from_rgb(0xbf,0xbf,0xbf),
        fg_dim: Color32::from_rgb(0x8c,0x8c,0x8c),
        fg_disabled: Color32::from_rgb(0x55,0x55,0x55),
        fg_bright: Color32::from_rgb(0xed,0xed,0xed),
        bg: Color32::from_rgb(0x19, 0x1A, 0x1B),
        editor_bg: Color32::from_rgb(0x12, 0x13, 0x14),
        panel_alt: Color32::from_rgb(0x20,0x21,0x22),
        hover: Color32::from_rgb(0x24,0x25,0x26),
        welcome_card: Color32::from_rgb(0x2b,0x2b,0x2b),
        active: Color32::from_rgb(0x31,0x32,0x33),
        border: Color32::from_rgb(0x2a,0x2b,0x2c),
        input_border: Color32::from_rgb(0x33, 0x35, 0x36),
        accent: Color32::from_rgb(0x39, 0x94, 0xBC),
        button: Color32::from_rgb(0x29, 0x7a, 0xa0),
        button_hover: Color32::from_rgb(0x2b, 0x7d, 0xa3),
        badge: Color32::from_rgb(0x30,0x7e,0x9f),
        link: Color32::from_rgb(0x48, 0xA0, 0xC7),
        selection: Color32::from_rgba_premultiplied(0x27,0x67,0x82,0xdd),
        line_highlight: Color32::from_rgb(0x24, 0x25, 0x26),
        editor_fg: Color32::from_rgb(0xBB, 0xBE, 0xBF),
        error: Color32::from_rgb(0xf4,0x87,0x71),
        warning: Color32::from_rgb(0xe5,0xba,0x7d),
        success: Color32::from_rgb(0x72,0xc8,0x92),
        syn_keyword: Color32::from_rgb(0x56, 0x9c, 0xd6),
        syn_string: Color32::from_rgb(0xa5, 0xd6, 0xff),
        syn_comment: Color32::from_rgb(0x8b, 0x94, 0x9e),
        syn_type: Color32::from_rgb(0x4e, 0xc9, 0xb0),
        syn_function: Color32::from_rgb(0xd2, 0xa8, 0xff),
        syn_number: Color32::from_rgb(0x79, 0xc0, 0xff),
        syn_variable: Color32::from_rgb(0xc9, 0xd1, 0xd9),
        syn_operator: Color32::from_rgb(0xd4, 0xd4, 0xd4),
        syn_property: Color32::from_rgb(0x9c, 0xdc, 0xfe),
        syn_control: Color32::from_rgb(0x56,0x9c,0xd6),
        syn_bracket: Color32::from_rgb(0xd7,0xba,0x7d),
        syn_md_heading: Color32::from_rgb(0x79,0xc0,0xff),
    };
    pub const THEME_2026_LIGHT: Palette = Palette {
        fg: Color32::from_rgb(0x3b,0x3b,0x3b),
        fg_dim: Color32::from_rgb(0x6f,0x6f,0x6f),
        fg_disabled: Color32::from_rgb(0xb0,0xb0,0xb0),
        fg_bright: Color32::from_rgb(0x11,0x11,0x11),
        bg: Color32::from_rgb(0xFA, 0xFA, 0xFD),
        editor_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        panel_alt: Color32::from_rgb(0xe8,0xe8,0xe8),
        hover: Color32::from_rgb(0xe0,0xe0,0xe0),
        welcome_card: Color32::from_rgb(0xf0,0xf0,0xf0),
        active: Color32::from_rgb(0xd8,0xd8,0xd8),
        border: Color32::from_rgb(0xd4,0xd4,0xd4),
        input_border: Color32::from_rgb(0xD8, 0xD8, 0xD8),
        accent: Color32::from_rgb(0x00, 0x69, 0xCC),
        button: Color32::from_rgb(0x00, 0x69, 0xCC),
        button_hover: Color32::from_rgb(0x02,0x62,0x9c),
        badge: Color32::from_rgb(0x00,0x7a,0xcc),
        link: Color32::from_rgb(0x00, 0x69, 0xCC),
        selection: Color32::from_rgba_premultiplied(0xad,0xd6,0xff,0xdd),
        line_highlight: Color32::from_rgb(0xEA, 0xEA, 0xEA),
        editor_fg: Color32::from_rgb(0x20, 0x20, 0x20),
        error: Color32::from_rgb(0xf4,0x87,0x71),
        warning: Color32::from_rgb(0xe5,0xba,0x7d),
        success: Color32::from_rgb(0x72,0xc8,0x92),
        syn_keyword: Color32::from_rgb(0xcf, 0x22, 0x2e),
        syn_string: Color32::from_rgb(0x0a, 0x30, 0x69),
        syn_comment: Color32::from_rgb(0x6e, 0x77, 0x81),
        syn_type: Color32::from_rgb(0x4e, 0xc9, 0xb0),
        syn_function: Color32::from_rgb(0x82, 0x50, 0xdf),
        syn_number: Color32::from_rgb(0xb5, 0xce, 0xa8),
        syn_variable: Color32::from_rgb(0x95, 0x38, 0x00),
        syn_operator: Color32::from_rgb(0xd4, 0xd4, 0xd4),
        syn_property: Color32::from_rgb(0x9c, 0xdc, 0xfe),
        syn_control: Color32::from_rgb(0xaf,0x00,0xdb),
        syn_bracket: Color32::from_rgb(0x04,0x31,0x99),
        syn_md_heading: Color32::from_rgb(0x00,0x70,0xc0),
    };
    pub const THEME_DARK_PLUS: Palette = Palette {
        fg: Color32::from_rgb(0xbf,0xbf,0xbf),
        fg_dim: Color32::from_rgb(0x8c,0x8c,0x8c),
        fg_disabled: Color32::from_rgb(0x55,0x55,0x55),
        fg_bright: Color32::from_rgb(0xed,0xed,0xed),
        bg: Color32::from_rgb(0x25,0x25,0x26),
        editor_bg: Color32::from_rgb(0x1e,0x1e,0x1e),
        panel_alt: Color32::from_rgb(0x20,0x21,0x22),
        hover: Color32::from_rgb(0x24,0x25,0x26),
        welcome_card: Color32::from_rgb(0x2b,0x2b,0x2b),
        active: Color32::from_rgb(0x31,0x32,0x33),
        border: Color32::from_rgb(0x2a,0x2b,0x2c),
        input_border: Color32::from_rgb(0x33,0x35,0x36),
        accent: Color32::from_rgb(0x39,0x94,0xbc),
        button: Color32::from_rgb(0x29,0x7a,0xa0),
        button_hover: Color32::from_rgb(0x2b,0x7d,0xa3),
        badge: Color32::from_rgb(0x30,0x7e,0x9f),
        link: Color32::from_rgb(0x48,0xa0,0xc7),
        selection: Color32::from_rgba_premultiplied(0x27,0x67,0x82,0xdd),
        line_highlight: Color32::from_rgb(0x24,0x25,0x26),
        editor_fg: Color32::from_rgb(0xd4,0xd4,0xd4),
        error: Color32::from_rgb(0xf4,0x87,0x71),
        warning: Color32::from_rgb(0xe5,0xba,0x7d),
        success: Color32::from_rgb(0x72,0xc8,0x92),
        syn_keyword: Color32::from_rgb(0xC5, 0x86, 0xC0),
        syn_string: Color32::from_rgb(0xce, 0x91, 0x78),
        syn_comment: Color32::from_rgb(0x6a, 0x99, 0x55),
        syn_type: Color32::from_rgb(0x4E, 0xC9, 0xB0),
        syn_function: Color32::from_rgb(0xDC, 0xDC, 0xAA),
        syn_number: Color32::from_rgb(0xb5, 0xce, 0xa8),
        syn_variable: Color32::from_rgb(0x9C, 0xDC, 0xFE),
        syn_operator: Color32::from_rgb(0xd4, 0xd4, 0xd4),
        syn_property: Color32::from_rgb(0x9c, 0xdc, 0xfe),
        syn_control: Color32::from_rgb(0xc5,0x86,0xc0),
        syn_bracket: Color32::from_rgb(0xd7,0xba,0x7d),
        syn_md_heading: Color32::from_rgb(0x79,0xc0,0xff),
    };
    pub const THEME_LIGHT_PLUS: Palette = Palette {
        fg: Color32::from_rgb(0x3b,0x3b,0x3b),
        fg_dim: Color32::from_rgb(0x6f,0x6f,0x6f),
        fg_disabled: Color32::from_rgb(0xb0,0xb0,0xb0),
        fg_bright: Color32::from_rgb(0x11,0x11,0x11),
        bg: Color32::from_rgb(0xf3,0xf3,0xf3),
        editor_bg: Color32::from_rgb(0xff,0xff,0xff),
        panel_alt: Color32::from_rgb(0xe8,0xe8,0xe8),
        hover: Color32::from_rgb(0xe0,0xe0,0xe0),
        welcome_card: Color32::from_rgb(0xf0,0xf0,0xf0),
        active: Color32::from_rgb(0xd8,0xd8,0xd8),
        border: Color32::from_rgb(0xd4,0xd4,0xd4),
        input_border: Color32::from_rgb(0xce,0xce,0xce),
        accent: Color32::from_rgb(0x00,0x7a,0xcc),
        button: Color32::from_rgb(0x00,0x7a,0xcc),
        button_hover: Color32::from_rgb(0x02,0x62,0x9c),
        badge: Color32::from_rgb(0x00,0x7a,0xcc),
        link: Color32::from_rgb(0x00,0x6a,0xbe),
        selection: Color32::from_rgba_premultiplied(0xad,0xd6,0xff,0xdd),
        line_highlight: Color32::from_rgb(0xf0,0xf0,0xf0),
        editor_fg: Color32::from_rgb(0x1f,0x1f,0x1f),
        error: Color32::from_rgb(0xf4,0x87,0x71),
        warning: Color32::from_rgb(0xe5,0xba,0x7d),
        success: Color32::from_rgb(0x72,0xc8,0x92),
        syn_keyword: Color32::from_rgb(0xAF, 0x00, 0xDB),
        syn_string: Color32::from_rgb(0xce, 0x91, 0x78),
        syn_comment: Color32::from_rgb(0x6a, 0x99, 0x55),
        syn_type: Color32::from_rgb(0x26, 0x7f, 0x99),
        syn_function: Color32::from_rgb(0x79, 0x5E, 0x26),
        syn_number: Color32::from_rgb(0xb5, 0xce, 0xa8),
        syn_variable: Color32::from_rgb(0x00, 0x10, 0x80),
        syn_operator: Color32::from_rgb(0xd4, 0xd4, 0xd4),
        syn_property: Color32::from_rgb(0x9c, 0xdc, 0xfe),
        syn_control: Color32::from_rgb(0xaf,0x00,0xdb),
        syn_bracket: Color32::from_rgb(0x04,0x31,0x99),
        syn_md_heading: Color32::from_rgb(0x00,0x70,0xc0),
    };
    pub const THEME_DARK_MODERN: Palette = Palette {
        fg: Color32::from_rgb(0xbf,0xbf,0xbf),
        fg_dim: Color32::from_rgb(0x8c,0x8c,0x8c),
        fg_disabled: Color32::from_rgb(0x55,0x55,0x55),
        fg_bright: Color32::from_rgb(0xed,0xed,0xed),
        bg: Color32::from_rgb(0x18, 0x18, 0x18),
        editor_bg: Color32::from_rgb(0x1F, 0x1F, 0x1F),
        panel_alt: Color32::from_rgb(0x20,0x21,0x22),
        hover: Color32::from_rgb(0x24,0x25,0x26),
        welcome_card: Color32::from_rgb(0x2b,0x2b,0x2b),
        active: Color32::from_rgb(0x31,0x32,0x33),
        border: Color32::from_rgb(0x2a,0x2b,0x2c),
        input_border: Color32::from_rgb(0x3C, 0x3C, 0x3C),
        accent: Color32::from_rgb(0x00, 0x78, 0xD4),
        button: Color32::from_rgb(0x00, 0x78, 0xD4),
        button_hover: Color32::from_rgb(0x2b,0x7d,0xa3),
        badge: Color32::from_rgb(0x30,0x7e,0x9f),
        link: Color32::from_rgb(0x4d, 0xaa, 0xfc),
        selection: Color32::from_rgba_premultiplied(0x27,0x67,0x82,0xdd),
        line_highlight: Color32::from_rgb(0x24,0x25,0x26),
        editor_fg: Color32::from_rgb(0xCC, 0xCC, 0xCC),
        error: Color32::from_rgb(0xf4,0x87,0x71),
        warning: Color32::from_rgb(0xe5,0xba,0x7d),
        success: Color32::from_rgb(0x72,0xc8,0x92),
        syn_keyword: Color32::from_rgb(0x56, 0x9c, 0xd6),
        syn_string: Color32::from_rgb(0xce, 0x91, 0x78),
        syn_comment: Color32::from_rgb(0x6a, 0x99, 0x55),
        syn_type: Color32::from_rgb(0x4e, 0xc9, 0xb0),
        syn_function: Color32::from_rgb(0xdc, 0xdc, 0xaa),
        syn_number: Color32::from_rgb(0xb5, 0xce, 0xa8),
        syn_variable: Color32::from_rgb(0x9c, 0xdc, 0xfe),
        syn_operator: Color32::from_rgb(0xd4, 0xd4, 0xd4),
        syn_property: Color32::from_rgb(0x9c, 0xdc, 0xfe),
        syn_control: Color32::from_rgb(0xc5,0x86,0xc0),
        syn_bracket: Color32::from_rgb(0xd7,0xba,0x7d),
        syn_md_heading: Color32::from_rgb(0x79,0xc0,0xff),
    };
    pub const THEME_LIGHT_MODERN: Palette = Palette {
        fg: Color32::from_rgb(0x3b,0x3b,0x3b),
        fg_dim: Color32::from_rgb(0x6f,0x6f,0x6f),
        fg_disabled: Color32::from_rgb(0xb0,0xb0,0xb0),
        fg_bright: Color32::from_rgb(0x11,0x11,0x11),
        bg: Color32::from_rgb(0xF8, 0xF8, 0xF8),
        editor_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        panel_alt: Color32::from_rgb(0xe8,0xe8,0xe8),
        hover: Color32::from_rgb(0xe0,0xe0,0xe0),
        welcome_card: Color32::from_rgb(0xf0,0xf0,0xf0),
        active: Color32::from_rgb(0xd8,0xd8,0xd8),
        border: Color32::from_rgb(0xd4,0xd4,0xd4),
        input_border: Color32::from_rgb(0xCE, 0xCE, 0xCE),
        accent: Color32::from_rgb(0x00, 0x5F, 0xB8),
        button: Color32::from_rgb(0x00, 0x5F, 0xB8),
        button_hover: Color32::from_rgb(0x02,0x62,0x9c),
        badge: Color32::from_rgb(0x00,0x7a,0xcc),
        link: Color32::from_rgb(0x00, 0x5F, 0xB8),
        selection: Color32::from_rgba_premultiplied(0xad,0xd6,0xff,0xdd),
        line_highlight: Color32::from_rgb(0xf0,0xf0,0xf0),
        editor_fg: Color32::from_rgb(0x3B, 0x3B, 0x3B),
        error: Color32::from_rgb(0xf4,0x87,0x71),
        warning: Color32::from_rgb(0xe5,0xba,0x7d),
        success: Color32::from_rgb(0x72,0xc8,0x92),
        syn_keyword: Color32::from_rgb(0x56, 0x9c, 0xd6),
        syn_string: Color32::from_rgb(0xce, 0x91, 0x78),
        syn_comment: Color32::from_rgb(0x6a, 0x99, 0x55),
        syn_type: Color32::from_rgb(0x4e, 0xc9, 0xb0),
        syn_function: Color32::from_rgb(0xdc, 0xdc, 0xaa),
        syn_number: Color32::from_rgb(0xb5, 0xce, 0xa8),
        syn_variable: Color32::from_rgb(0x9c, 0xdc, 0xfe),
        syn_operator: Color32::from_rgb(0xd4, 0xd4, 0xd4),
        syn_property: Color32::from_rgb(0x9c, 0xdc, 0xfe),
        syn_control: Color32::from_rgb(0xaf,0x00,0xdb),
        syn_bracket: Color32::from_rgb(0x04,0x31,0x99),
        syn_md_heading: Color32::from_rgb(0x00,0x70,0xc0),
    };
    pub const THEME_DARK_VS: Palette = Palette {
        fg: Color32::from_rgb(0xbf,0xbf,0xbf),
        fg_dim: Color32::from_rgb(0x8c,0x8c,0x8c),
        fg_disabled: Color32::from_rgb(0x55,0x55,0x55),
        fg_bright: Color32::from_rgb(0xed,0xed,0xed),
        bg: Color32::from_rgb(0x25,0x25,0x26),
        editor_bg: Color32::from_rgb(0x1E, 0x1E, 0x1E),
        panel_alt: Color32::from_rgb(0x20,0x21,0x22),
        hover: Color32::from_rgb(0x24,0x25,0x26),
        welcome_card: Color32::from_rgb(0x2b,0x2b,0x2b),
        active: Color32::from_rgb(0x31,0x32,0x33),
        border: Color32::from_rgb(0x2a,0x2b,0x2c),
        input_border: Color32::from_rgb(0x33,0x35,0x36),
        accent: Color32::from_rgb(0x39,0x94,0xbc),
        button: Color32::from_rgb(0x29,0x7a,0xa0),
        button_hover: Color32::from_rgb(0x2b,0x7d,0xa3),
        badge: Color32::from_rgb(0x30,0x7e,0x9f),
        link: Color32::from_rgb(0x48,0xa0,0xc7),
        selection: Color32::from_rgba_premultiplied(0x27,0x67,0x82,0xdd),
        line_highlight: Color32::from_rgb(0x24,0x25,0x26),
        editor_fg: Color32::from_rgb(0xD4, 0xD4, 0xD4),
        error: Color32::from_rgb(0xf4,0x87,0x71),
        warning: Color32::from_rgb(0xe5,0xba,0x7d),
        success: Color32::from_rgb(0x72,0xc8,0x92),
        syn_keyword: Color32::from_rgb(0x56, 0x9c, 0xd6),
        syn_string: Color32::from_rgb(0xce, 0x91, 0x78),
        syn_comment: Color32::from_rgb(0x6A, 0x99, 0x55),
        syn_type: Color32::from_rgb(0x4e, 0xc9, 0xb0),
        syn_function: Color32::from_rgb(0xdc, 0xdc, 0xaa),
        syn_number: Color32::from_rgb(0xb5, 0xce, 0xa8),
        syn_variable: Color32::from_rgb(0x9c, 0xdc, 0xfe),
        syn_operator: Color32::from_rgb(0xd4, 0xd4, 0xd4),
        syn_property: Color32::from_rgb(0x9c, 0xdc, 0xfe),
        syn_control: Color32::from_rgb(0xc5,0x86,0xc0),
        syn_bracket: Color32::from_rgb(0xd7,0xba,0x7d),
        syn_md_heading: Color32::from_rgb(0x79,0xc0,0xff),
    };
    pub const THEME_LIGHT_VS: Palette = Palette {
        fg: Color32::from_rgb(0x3b,0x3b,0x3b),
        fg_dim: Color32::from_rgb(0x6f,0x6f,0x6f),
        fg_disabled: Color32::from_rgb(0xb0,0xb0,0xb0),
        fg_bright: Color32::from_rgb(0x11,0x11,0x11),
        bg: Color32::from_rgb(0xf3,0xf3,0xf3),
        editor_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        panel_alt: Color32::from_rgb(0xe8,0xe8,0xe8),
        hover: Color32::from_rgb(0xe0,0xe0,0xe0),
        welcome_card: Color32::from_rgb(0xf0,0xf0,0xf0),
        active: Color32::from_rgb(0xd8,0xd8,0xd8),
        border: Color32::from_rgb(0xd4,0xd4,0xd4),
        input_border: Color32::from_rgb(0xce,0xce,0xce),
        accent: Color32::from_rgb(0x00,0x7a,0xcc),
        button: Color32::from_rgb(0x00,0x7a,0xcc),
        button_hover: Color32::from_rgb(0x02,0x62,0x9c),
        badge: Color32::from_rgb(0x00,0x7a,0xcc),
        link: Color32::from_rgb(0x00,0x6a,0xbe),
        selection: Color32::from_rgba_premultiplied(0xad,0xd6,0xff,0xdd),
        line_highlight: Color32::from_rgb(0xf0,0xf0,0xf0),
        editor_fg: Color32::from_rgb(0x00, 0x00, 0x00),
        error: Color32::from_rgb(0xf4,0x87,0x71),
        warning: Color32::from_rgb(0xe5,0xba,0x7d),
        success: Color32::from_rgb(0x72,0xc8,0x92),
        syn_keyword: Color32::from_rgb(0x00, 0x00, 0xff),
        syn_string: Color32::from_rgb(0xa3, 0x15, 0x15),
        syn_comment: Color32::from_rgb(0x00, 0x80, 0x00),
        syn_type: Color32::from_rgb(0x4e, 0xc9, 0xb0),
        syn_function: Color32::from_rgb(0xdc, 0xdc, 0xaa),
        syn_number: Color32::from_rgb(0x09, 0x86, 0x58),
        syn_variable: Color32::from_rgb(0x9c, 0xdc, 0xfe),
        syn_operator: Color32::from_rgb(0x00, 0x00, 0x00),
        syn_property: Color32::from_rgb(0xe5, 0x00, 0x00),
        syn_control: Color32::from_rgb(0xaf,0x00,0xdb),
        syn_bracket: Color32::from_rgb(0x04,0x31,0x99),
        syn_md_heading: Color32::from_rgb(0x00,0x70,0xc0),
    };
    pub const THEME_HC_BLACK: Palette = Palette {
        fg: Color32::from_rgb(0xbf,0xbf,0xbf),
        fg_dim: Color32::from_rgb(0x8c,0x8c,0x8c),
        fg_disabled: Color32::from_rgb(0x55,0x55,0x55),
        fg_bright: Color32::from_rgb(0xed,0xed,0xed),
        bg: Color32::from_rgb(0x25,0x25,0x26),
        editor_bg: Color32::from_rgb(0x00, 0x00, 0x00),
        panel_alt: Color32::from_rgb(0x20,0x21,0x22),
        hover: Color32::from_rgb(0x24,0x25,0x26),
        welcome_card: Color32::from_rgb(0x2b,0x2b,0x2b),
        active: Color32::from_rgb(0x31,0x32,0x33),
        border: Color32::from_rgb(0x2a,0x2b,0x2c),
        input_border: Color32::from_rgb(0x33,0x35,0x36),
        accent: Color32::from_rgb(0x39,0x94,0xbc),
        button: Color32::from_rgb(0x29,0x7a,0xa0),
        button_hover: Color32::from_rgb(0x2b,0x7d,0xa3),
        badge: Color32::from_rgb(0x30,0x7e,0x9f),
        link: Color32::from_rgb(0x48,0xa0,0xc7),
        selection: Color32::from_rgba_premultiplied(0x27,0x67,0x82,0xdd),
        line_highlight: Color32::from_rgb(0x24,0x25,0x26),
        editor_fg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        error: Color32::from_rgb(0xf4,0x87,0x71),
        warning: Color32::from_rgb(0xe5,0xba,0x7d),
        success: Color32::from_rgb(0x72,0xc8,0x92),
        syn_keyword: Color32::from_rgb(0x56, 0x9c, 0xd6),
        syn_string: Color32::from_rgb(0xce, 0x91, 0x78),
        syn_comment: Color32::from_rgb(0x7c, 0xa6, 0x68),
        syn_type: Color32::from_rgb(0x4E, 0xC9, 0xB0),
        syn_function: Color32::from_rgb(0xDC, 0xDC, 0xAA),
        syn_number: Color32::from_rgb(0xb5, 0xce, 0xa8),
        syn_variable: Color32::from_rgb(0x9C, 0xDC, 0xFE),
        syn_operator: Color32::from_rgb(0xd4, 0xd4, 0xd4),
        syn_property: Color32::from_rgb(0xd4, 0xd4, 0xd4),
        syn_control: Color32::from_rgb(0xc5,0x86,0xc0),
        syn_bracket: Color32::from_rgb(0xd7,0xba,0x7d),
        syn_md_heading: Color32::from_rgb(0x79,0xc0,0xff),
    };
    pub const THEME_HC_LIGHT: Palette = Palette {
        fg: Color32::from_rgb(0xbf,0xbf,0xbf),
        fg_dim: Color32::from_rgb(0x8c,0x8c,0x8c),
        fg_disabled: Color32::from_rgb(0x55,0x55,0x55),
        fg_bright: Color32::from_rgb(0xed,0xed,0xed),
        bg: Color32::from_rgb(0x25,0x25,0x26),
        editor_bg: Color32::from_rgb(0x1e,0x1e,0x1e),
        panel_alt: Color32::from_rgb(0x20,0x21,0x22),
        hover: Color32::from_rgb(0x24,0x25,0x26),
        welcome_card: Color32::from_rgb(0x2b,0x2b,0x2b),
        active: Color32::from_rgb(0x31,0x32,0x33),
        border: Color32::from_rgb(0x2a,0x2b,0x2c),
        input_border: Color32::from_rgb(0x33,0x35,0x36),
        accent: Color32::from_rgb(0x39,0x94,0xbc),
        button: Color32::from_rgb(0x29,0x7a,0xa0),
        button_hover: Color32::from_rgb(0x2b,0x7d,0xa3),
        badge: Color32::from_rgb(0x30,0x7e,0x9f),
        link: Color32::from_rgb(0x48,0xa0,0xc7),
        selection: Color32::from_rgba_premultiplied(0x27,0x67,0x82,0xdd),
        line_highlight: Color32::from_rgb(0x24,0x25,0x26),
        editor_fg: Color32::from_rgb(0xd4,0xd4,0xd4),
        error: Color32::from_rgb(0xf4,0x87,0x71),
        warning: Color32::from_rgb(0xe5,0xba,0x7d),
        success: Color32::from_rgb(0x72,0xc8,0x92),
        syn_keyword: Color32::from_rgb(0x0F, 0x4A, 0x85),
        syn_string: Color32::from_rgb(0x0F, 0x4A, 0x85),
        syn_comment: Color32::from_rgb(0x51, 0x51, 0x51),
        syn_type: Color32::from_rgb(0x18, 0x5E, 0x73),
        syn_function: Color32::from_rgb(0x5e, 0x2c, 0xbc),
        syn_number: Color32::from_rgb(0x09, 0x6d, 0x48),
        syn_variable: Color32::from_rgb(0x00, 0x10, 0x80),
        syn_operator: Color32::from_rgb(0x00, 0x00, 0x00),
        syn_property: Color32::from_rgb(0x26, 0x4F, 0x78),
        syn_control: Color32::from_rgb(0xc5,0x86,0xc0),
        syn_bracket: Color32::from_rgb(0xd7,0xba,0x7d),
        syn_md_heading: Color32::from_rgb(0x79,0xc0,0xff),
    };
pub static BUILTIN_THEMES: &[(&str, &Palette)] = &[
    ("2026 Dark", &THEME_2026_DARK),
    ("2026 Light", &THEME_2026_LIGHT),
    ("Dark Modern", &THEME_DARK_MODERN),
    ("Light Modern", &THEME_LIGHT_MODERN),
    ("Dark+", &THEME_DARK_PLUS),
    ("Light+", &THEME_LIGHT_PLUS),
    ("Dark (Visual Studio)", &THEME_DARK_VS),
    ("Light (Visual Studio)", &THEME_LIGHT_VS),
    ("High Contrast Black", &THEME_HC_BLACK),
    ("High Contrast Light", &THEME_HC_LIGHT),
];

static CURRENT: LazyLock<RwLock<Palette>> = LazyLock::new(|| RwLock::new(THEME_2026_DARK));

pub fn current_palette() -> Palette {
    CURRENT.read().map(|guard| *guard).unwrap_or(THEME_2026_DARK)
}

pub fn apply_theme(name: &str) -> bool {
    for (label, palette) in BUILTIN_THEMES {
        if *label == name {
            if let Ok(mut guard) = CURRENT.write() { *guard = **palette; }
            return true;
        }
    }
    false
}

pub fn current_theme_name(default: &str) -> String {
    if let Ok(guard) = CURRENT.read() {
        for (label, palette) in BUILTIN_THEMES {
            if **palette == *guard { return label.to_string(); }
        }
    }
    default.to_string()
}

macro_rules! getter {
    ($fn_name:ident, $field:ident) => {
        #[inline]
        pub fn $fn_name() -> Color32 {
            CURRENT.read().map(|g| g.$field).unwrap_or(THEME_2026_DARK.$field)
        }
    };
}
getter!(FG, fg);
getter!(FG_DIM, fg_dim);
getter!(FG_DISABLED, fg_disabled);
getter!(FG_BRIGHT, fg_bright);
getter!(BG, bg);
getter!(EDITOR_BG, editor_bg);
getter!(PANEL_ALT, panel_alt);
getter!(HOVER, hover);
getter!(WELCOME_CARD, welcome_card);
getter!(ACTIVE, active);
getter!(BORDER, border);
getter!(INPUT_BORDER, input_border);
getter!(ACCENT, accent);
getter!(BUTTON, button);
getter!(BUTTON_HOVER, button_hover);
getter!(BADGE, badge);
getter!(LINK, link);
getter!(SELECTION, selection);
getter!(LINE_HIGHLIGHT, line_highlight);
getter!(EDITOR_FG, editor_fg);
getter!(ERROR, error);
getter!(WARNING, warning);
getter!(SUCCESS, success);
getter!(SYN_KEYWORD, syn_keyword);
getter!(SYN_STRING, syn_string);
getter!(SYN_COMMENT, syn_comment);
getter!(SYN_TYPE, syn_type);
getter!(SYN_FUNCTION, syn_function);
getter!(SYN_NUMBER, syn_number);
getter!(SYN_VARIABLE, syn_variable);
getter!(SYN_OPERATOR, syn_operator);
getter!(SYN_PROPERTY, syn_property);
getter!(SYN_CONTROL, syn_control);
getter!(SYN_BRACKET, syn_bracket);
getter!(SYN_MD_HEADING, syn_md_heading);
