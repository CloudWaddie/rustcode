use super::*;
use controls::{label, text_width};
use layout::TitleLayout;

pub(super) const MENUS: [&str; 8] = [
    "File",
    "Edit",
    "Selection",
    "View",
    "Go",
    "Run",
    "Terminal",
    "Help",
];

impl VSCodeClone {
    fn menu_buttons(&mut self, ui: &mut Ui, bar: Rect, position: TitleLayout) {
        let mode = self.str_setting("window.menuBarVisibility", "classic");
        self.menu_anchor = bar.left() + 35.0;
        if mode == "hidden" {
            return;
        }
        let p = ui.painter().clone();
        let mut x = bar.left() + 35.0;
        let limit = position.menu_limit();
        let hamburger = mode == "compact" || limit - x < 90.0;
        let mut visible = 0;
        for (index, name) in MENUS.into_iter().enumerate() {
            let w = (text_width(&p, name, font(13.0)).ceil() + 16.0).max(30.0);
            let overflow = hamburger || index >= 6 || x + w + 32.0 > limit;
            let text = if overflow { "..." } else { name };
            let size = if hamburger {
                38.0
            } else if overflow {
                32.0
            } else {
                w
            };
            let hit = Rect::from_min_size(Pos2::new(x, bar.top() + 6.0), Vec2::new(size, 24.0));
            let response = Self::hover_response(ui, hit, &format!("menu-{text}"));
            let open = self.open_menu == Some(text);
            if open || response.hovered() {
                p.rect_filled(hit, 5, HOVER());
            }
            let color = if open || response.hovered() {
                FG()
            } else {
                FG_DIM()
            };
            if overflow {
                p.text(
                    hit.center(),
                    Align2::CENTER_CENTER,
                    if hamburger {
                        icons::MENU
                    } else {
                        icons::ELLIPSIS
                    }
                    .to_string(),
                    font(16.0),
                    color,
                );
            } else {
                p.text(
                    hit.center() - Vec2::new(0., 2.),
                    Align2::CENTER_CENTER,
                    text,
                    font(13.0),
                    color,
                );
                visible += 1;
            }
            let switching = response.hovered()
                && self
                    .open_menu
                    .is_some_and(|menu| MENUS.contains(&menu) || menu == "...");
            if response.clicked()
                || (switching && !open && ui.input(|i| i.pointer.delta() != Vec2::ZERO))
            {
                if open {
                    self.open_menu = None;
                } else {
                    self.begin_menu(ui.ctx(), text, false);
                }
            }
            if self.open_menu == Some(text)
                || (overflow && self.open_menu.is_some_and(|m| MENUS[index..].contains(&m)))
            {
                self.menu_anchor = hit.left();
            }
            x += size - if index == 1 || index == 4 { 1. } else { 0. };
            if overflow {
                break;
            }
        }
        self.visible_menu_count = visible;
    }

    pub(super) fn draw_titlebar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        let focused = ui.input(|i| i.viewport().focused.unwrap_or(true));
        let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        p.rect_filled(
            rect,
            0,
            if focused {
                themed("titleBar.activeBackground", BG())
            } else {
                themed("titleBar.inactiveBackground", EDITOR_BG())
            },
        );
        let drag = ui.interact(
            rect,
            ui.scope_id().with("title-drag"),
            Sense::click_and_drag(),
        );
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }

        let logo =
            Rect::from_center_size(rect.left_center() + Vec2::new(18.0, 0.5), Vec2::splat(16.0));
        if self.logo_texture.is_none() {
            if let Ok(image) = image::load_from_memory(CODE_ICON_PNG) {
                let rgba = image.to_rgba8();
                self.logo_texture = Some(ui.ctx().load_texture(
                    "application-icon",
                    egui::ColorImage::from_rgba_unmultiplied(
                        [rgba.width() as usize, rgba.height() as usize],
                        rgba.as_raw(),
                    ),
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        if let Some(texture) = &self.logo_texture {
            p.image(
                texture.id(),
                logo,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                Color32::WHITE,
            );
        }

        let layout = TitleLayout::new(rect);
        self.menu_buttons(ui, rect, layout);
        let field = layout.field;
        let cc = Self::hover_response(
            ui,
            Rect::from_min_max(field.min, field.max - Vec2::new(52., 0.)),
            "command-center",
        )
        .on_hover_text("Search files by name (Ctrl+P)");
        if cc.clicked() {
            self.show_picker("");
        }
        let border = if BG() == THEME_2026_DARK.bg {
            Color32::from_rgb(46, 48, 49)
        } else {
            INPUT_BORDER()
        };
        p.rect_filled(field, 4, if cc.hovered() { HOVER() } else { BG() });
        p.rect_stroke(field, 4, Stroke::new(1., border), StrokeKind::Inside);
        let name_rect = Rect::from_min_max(
            field.min + Vec2::new(11., -2.),
            field.max - Vec2::new(56., 2.),
        );
        label(
            &p,
            name_rect,
            if self.workspace_name.is_empty() {
                "Search"
            } else {
                &self.workspace_name
            },
            font(13.),
            if cc.hovered() { FG() } else { FG_DIM() },
        );
        p.line_segment(
            [
                field.right_center() + Vec2::new(-51.5, -7.),
                field.right_center() + Vec2::new(-51.5, 7.),
            ],
            Stroke::new(1., border),
        );
        for (i, (dx, icon, tip)) in [
            (-36., icons::CHAT_SPARKLE, "Open Chat (Ctrl+Alt+I)"),
            (-12., icons::CHEVRON_DOWN, "Chat Actions"),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::from_center_size(
                field.right_center() + Vec2::new(dx, 0.),
                Vec2::new(22., 20.),
            );
            let response =
                Self::hover_response(ui, r, &format!("command-chat-{i}")).on_hover_text(tip);
            Self::paint_hover(ui, &response, r, 3, 0x16);
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                icon.to_string(),
                font(if i == 0 { 16. } else { 12. }),
                FG(),
            );
            if response.clicked() {
                if i == 0 {
                    self.focus_chat();
                } else {
                    self.show_picker(">Chat: ");
                }
            }
        }
        if layout.nav {
            for (i, icon) in [icons::ARROW_LEFT, icons::ARROW_RIGHT]
                .into_iter()
                .enumerate()
            {
                let center = field.left_center() + Vec2::new(-41. + i as f32 * 26., 0.);
                let hit = Rect::from_center_size(center, Vec2::splat(22.));
                let enabled = if i == 0 {
                    !self.navigation_history.is_empty()
                } else {
                    self.navigation_index + 1 < self.navigation_history.len() as isize
                };
                if enabled {
                    if Self::draw_icon_button(ui, hit, icon, &format!("nav-{i}"), false) {
                        self.navigate_history(if i == 0 { -1 } else { 1 });
                    }
                } else {
                    p.text(
                        center,
                        Align2::CENTER_CENTER,
                        icon.to_string(),
                        font(16.),
                        FG_DISABLED(),
                    );
                }
            }
        }
        if let Some(sign) = layout.sign_in {
            let name = if !self.copilot_config.github_user.is_empty() {
                format!(
                    "@{}",
                    self.copilot_config
                        .github_user
                        .chars()
                        .take(6)
                        .collect::<String>()
                )
            } else if self.copilot_config.is_configured() {
                "Copilot".into()
            } else {
                "Sign In".into()
            };
            if Self::text_button(ui, sign, &name, "sign-in", true) {
                if self.copilot_config.is_configured() {
                    self.chat_visible = true;
                    self.copilot_settings_open = !self.copilot_settings_open;
                } else {
                    self.start_copilot_sign_in(ui.ctx());
                }
            }
            let agent =
                Rect::from_center_size(sign.left_center() - Vec2::new(16., 0.), Vec2::splat(22.));
            if Self::draw_icon_button(ui, agent, icons::AGENT, "title-agent", false) {
                self.focus_chat();
            }
        }

        let flipped = self.str_setting("workbench.sideBar.location", "left") == "right";
        let left_visible = if flipped {
            self.chat_visible
        } else {
            self.sidebar_visible
        };
        let right_visible = if flipped {
            self.sidebar_visible
        } else {
            self.chat_visible
        };
        let icons = [
            icons::LAYOUT,
            if left_visible {
                icons::LAYOUT_SIDEBAR_LEFT
            } else {
                icons::LAYOUT_LEFT_OFF
            },
            if self.panel_visible {
                icons::LAYOUT_PANEL
            } else {
                icons::LAYOUT_PANEL_OFF
            },
            if right_visible {
                icons::LAYOUT_SIDEBAR_RIGHT
            } else {
                icons::LAYOUT_RIGHT_OFF
            },
        ];
        for (i, icon) in icons.into_iter().take(layout.layout_count).enumerate() {
            let x = layout.controls_left - 15. - 26. * (layout.layout_count - 1 - i) as f32;
            let r = Rect::from_center_size(Pos2::new(x, field.center().y), Vec2::splat(22.));
            let action = if flipped && (i == 1 || i == 3) {
                4 - i
            } else {
                i
            };
            if Self::draw_icon_button(
                ui,
                r,
                icon,
                &format!("layout-{action}"),
                i == 0 && self.layout_picker.is_some(),
            ) {
                match action {
                    0 => self.toggle_layout_picker(ui.ctx()),
                    1 => self.sidebar_visible = !self.sidebar_visible,
                    2 => self.toggle_panel(ui.ctx()),
                    _ => self.chat_visible = !self.chat_visible,
                }
            }
        }
        for (i, tooltip) in [
            "Minimize",
            if maximized {
                "Restore Down"
            } else {
                "Maximize"
            },
            "Close",
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::from_min_size(
                Pos2::new(layout.controls_left + i as f32 * 32., rect.top()),
                Vec2::new(32., 34.),
            );
            let response =
                Self::hover_response(ui, r, &format!("window-{i}")).on_hover_text(tooltip);
            let close_hot = response.hovered() && i == 2;
            if response.hovered() {
                p.rect_filled(
                    r,
                    0,
                    if close_hot {
                        Color32::from_rgb(232, 17, 35)
                    } else {
                        HOVER()
                    },
                );
            }
            let c = r.center();
            let stroke = Stroke::new(2., if close_hot { Color32::WHITE } else { FG_DIM() });
            match i {
                0 => {
                    p.line_segment([c + Vec2::new(-5., 4.), c + Vec2::new(5., 4.)], stroke);
                }
                1 if maximized => {
                    p.text(
                        c,
                        Align2::CENTER_CENTER,
                        icons::CHROME_RESTORE.to_string(),
                        font(14.),
                        FG_DIM(),
                    );
                }
                1 => {
                    p.rect_stroke(
                        Rect::from_center_size(c, Vec2::splat(10.)),
                        0,
                        stroke,
                        StrokeKind::Inside,
                    );
                }
                _ => {
                    for dy in [4., -4.] {
                        p.line_segment([c + Vec2::new(-4., dy), c + Vec2::new(4., -dy)], stroke);
                    }
                }
            }
            if response.clicked() {
                ui.ctx().send_viewport_cmd(match i {
                    0 => ViewportCommand::Minimized(true),
                    1 => ViewportCommand::Maximized(!maximized),
                    _ => ViewportCommand::Close,
                });
            }
        }
    }

    pub(super) fn draw_info_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        let default = if BG() == THEME_2026_DARK.bg {
            Color32::from_rgb(54, 55, 56)
        } else {
            themed("list.activeSelectionBackground", ACTIVE())
        };
        p.rect_filled(rect, 0, themed("banner.background", default));
        let center = rect.center().y;
        let close =
            Rect::from_center_size(rect.right_center() - Vec2::new(21., 0.), Vec2::splat(24.));
        p.text(
            rect.left_center() + Vec2::new(18., 0.),
            Align2::CENTER_CENTER,
            icons::SHIELD.to_string(),
            font(16.),
            ACCENT(),
        );
        let full = if self.scope.multi() {
            "Restricted Mode is intended for safe code browsing. Trust this workspace to enable all features."
        } else if self.scope.is_empty() {
            "Restricted Mode is intended for safe code browsing. Trust this window to enable all features."
        } else {
            "Restricted Mode is intended for safe code browsing. Trust this folder to enable all features."
        };
        let msg = if rect.width() < 780. {
            "Restricted Mode limits workspace features."
        } else {
            full
        };
        let left = rect.left() + 32.;
        let show_learn = rect.width() >= 495.;
        let width = text_width(&p, msg, font(12.))
            .min((close.left() - left - if show_learn { 160. } else { 82. }).max(0.));
        label(
            &p,
            Rect::from_min_size(
                Pos2::new(left, rect.top() - 2.),
                Vec2::new(width + 2., rect.height()),
            ),
            msg,
            font(12.),
            FG_BRIGHT(),
        );
        let mut x = left + width + 15.;
        for (i, name) in ["Manage", "Learn More"].into_iter().enumerate() {
            if i == 1 && !show_learn {
                break;
            }
            let w = text_width(&p, name, font(12.));
            let r = Rect::from_min_size(Pos2::new(x - 4., rect.top() + 3.), Vec2::new(w + 8., 20.));
            let response = Self::hover_response(ui, r, &format!("trust-link-{i}"))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            p.text(
                Pos2::new(x, center - 2.),
                Align2::LEFT_CENTER,
                name,
                font(12.),
                FG_BRIGHT(),
            );
            if !response.hovered() {
                p.line_segment(
                    [Pos2::new(x, center + 5.5), Pos2::new(x + w, center + 5.5)],
                    Stroke::new(1., FG_BRIGHT()),
                );
            }
            if response.clicked() {
                if i == 0 {
                    self.trust_dialog_open = true;
                } else {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(
                        "https://code.visualstudio.com/docs/editor/workspace-trust",
                    ));
                }
            }
            x += w + 18.;
        }
        let response = Self::hover_response(ui, close, "close-info").on_hover_text("Close");
        Self::paint_hover(ui, &response, close, 4, 0x18);
        p.text(
            close.center(),
            Align2::CENTER_CENTER,
            icons::CLOSE.to_string(),
            font(16.),
            FG_BRIGHT(),
        );
        if response.clicked() {
            self.info_visible = false;
        }
    }

    pub(super) fn focus_chat(&mut self) {
        self.chat_visible = true;
        self.chat_focus_request = true;
        self.terminal_focused = false;
        self.editor_focus_request = false;
    }
}
