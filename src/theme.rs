use egui::Color32;

pub const FG: Color32 = Color32::from_rgb(0xbf, 0xbf, 0xbf);
pub const FG_DIM: Color32 = Color32::from_rgb(0x8c, 0x8c, 0x8c);
pub const FG_DISABLED: Color32 = Color32::from_rgb(0x55, 0x55, 0x55);
pub const FG_BRIGHT: Color32 = Color32::from_rgb(0xed, 0xed, 0xed);
pub const BG: Color32 = Color32::from_rgb(0x19, 0x1a, 0x1b);
pub const EDITOR_BG: Color32 = Color32::from_rgb(0x12, 0x13, 0x14);
pub const PANEL_ALT: Color32 = Color32::from_rgb(0x20, 0x21, 0x22);
pub const HOVER: Color32 = Color32::from_rgb(0x24, 0x25, 0x26);
pub const WELCOME_CARD: Color32 = Color32::from_rgb(0x2b, 0x2b, 0x2b);
pub const ACTIVE: Color32 = Color32::from_rgb(0x31, 0x32, 0x33);
pub const BORDER: Color32 = Color32::from_rgb(0x2a, 0x2b, 0x2c);
pub const INPUT_BORDER: Color32 = Color32::from_rgb(0x33, 0x35, 0x36);
pub const ACCENT: Color32 = Color32::from_rgb(0x39, 0x94, 0xbc);
pub const BUTTON: Color32 = Color32::from_rgb(0x29, 0x7a, 0xa0);
pub const BUTTON_HOVER: Color32 = Color32::from_rgb(0x2b, 0x7d, 0xa3);
pub const BADGE: Color32 = Color32::from_rgb(0x30, 0x7e, 0x9f);
pub const LINK: Color32 = Color32::from_rgb(0x48, 0xa0, 0xc7);
pub const SELECTION: Color32 = Color32::from_rgba_premultiplied(0x27, 0x67, 0x82, 0xdd);
pub const LINE_HIGHLIGHT: Color32 = Color32::from_rgb(0x24, 0x25, 0x26);
pub const EDITOR_FG: Color32 = Color32::from_rgb(0xbb, 0xbe, 0xbf);
pub const ERROR: Color32 = Color32::from_rgb(0xf4, 0x87, 0x71);
pub const WARNING: Color32 = Color32::from_rgb(0xe5, 0xba, 0x7d);
pub const SUCCESS: Color32 = Color32::from_rgb(0x72, 0xc8, 0x92);

pub const SYN_KEYWORD: Color32 = Color32::from_rgb(0x56, 0x9c, 0xd6);
pub const SYN_STRING: Color32 = Color32::from_rgb(0xa5, 0xd6, 0xff);
pub const SYN_COMMENT: Color32 = Color32::from_rgb(0x8b, 0x94, 0x9e);
pub const SYN_TYPE: Color32 = Color32::from_rgb(0xff, 0xa6, 0x57);
pub const SYN_FUNCTION: Color32 = Color32::from_rgb(0xd2, 0xa8, 0xff);
pub const SYN_NUMBER: Color32 = Color32::from_rgb(0x79, 0xc0, 0xff);
pub const SYN_VARIABLE: Color32 = Color32::from_rgb(0x9c, 0xdc, 0xfe);
pub const SYN_CONTROL: Color32 = Color32::from_rgb(0xc5, 0x86, 0xc0);
pub const SYN_OPERATOR: Color32 = Color32::from_rgb(0xd4, 0xd4, 0xd4);
pub const SYN_PROPERTY: Color32 = Color32::from_rgb(0x7e, 0xe7, 0x87);
pub const SYN_BRACKET: Color32 = Color32::from_rgb(0xd7, 0xba, 0x7d);
pub const SYN_MD_HEADING: Color32 = Color32::from_rgb(0x79, 0xc0, 0xff);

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

pub const THEME_2026_DARK: WorkbenchTheme = WorkbenchTheme {
    status_bar_background: BG,
    status_bar_foreground: FG,
    status_bar_debugging_background: Color32::from_rgb(0x39, 0x94, 0xbc),
    status_bar_item_hover_background: HOVER,
    editor_background: EDITOR_BG,
    editor_foreground: EDITOR_FG,
    side_bar_background: BG,
    activity_bar_background: BG,
    panel_background: BG,
    title_bar_active_background: BG,
    border: BORDER,
    accent: ACCENT,
};

pub const STATUS_BAR_HEIGHT: f32 = 22.0;
pub const STATUS_BAR_FLOATING_BOTTOM_PADDING: f32 = 6.0;

pub const TITLE_H: f32 = 35.0;
pub const INFO_H: f32 = 26.0;
pub const STATUS_H: f32 = STATUS_BAR_HEIGHT + STATUS_BAR_FLOATING_BOTTOM_PADDING;
pub const ACTIVITY_W: f32 = 48.0;
pub const SIDEBAR_W: f32 = 300.0;
pub const CHAT_W: f32 = 300.0;
pub const TAB_H: f32 = 32.0;
pub const CRUMB_H: f32 = 23.0;
pub const LINE_H: f32 = 19.0;
pub const FLOATING_PANEL_MARGIN: f32 = 4.0;
pub const FLOATING_PANEL_RADIUS: u8 = 8;
