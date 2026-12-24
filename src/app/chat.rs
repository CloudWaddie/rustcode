//! The auxiliary sidebar. Only a submitted message starts a model request.
//! Dismissed drafts, provider edits, and file context have independent state.
use super::*;
use crate::copilot::{CopilotConfig, DeviceCodeInfo};
use controls::{label, styled_label, text_width};
use std::sync::mpsc;

#[derive(Default, Copy, Clone, PartialEq, Eq)]
enum Mode {
    #[default]
    Agent,
    Ask,
    Plan,
    Edit,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Agent => "Agent",
            Self::Ask => "Ask",
            Self::Plan => "Plan",
            Self::Edit => "Edit",
        }
    }
    fn instruction(self) -> &'static str {
        match self {
            Self::Agent => {
                "Provide a concrete solution with code where useful. Do not claim to have edited files or run commands."
            }
            Self::Ask => {
                "Answer the question and explain the relevant code. Avoid unrelated changes."
            }
            Self::Plan => {
                "Produce an ordered implementation plan, list files affected, and suggest verification steps."
            }
            Self::Edit => {
                "Propose precise edits to the supplied code. Put replacement code in fenced code blocks."
            }
        }
    }
}

#[derive(Default, Copy, Clone)]
enum Context {
    #[default]
    Current,
    Attached(u64),
    Off,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    More,
    New,
    Context,
    Mode,
    Tools,
}

#[derive(Default)]
pub(super) struct Chat {
    pub maximized: bool,
    mode: Mode,
    context: Context,
    menu: Option<(Menu, Pos2)>,
    config: Option<CopilotConfig>,
    follow: bool,
    pending_run: Option<String>,
    device_rx: Option<mpsc::Receiver<Result<DeviceCodeInfo, String>>>,
}

struct ChatLayout {
    header: Rect,
    messages: Rect,
    card: Rect,
    input: Rect,
}

impl ChatLayout {
    fn measure(rect: Rect, has_file: bool, enroll_height: f32, lines: usize) -> Self {
        let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), TAB_H));
        let gutter = 13.0_f32.min(rect.width() * 0.08);
        let w = (rect.width() - 2. * gutter).min(820.);
        let x = (rect.center().x - w / 2.).round();
        let max_input = (rect.height() - TAB_H - 29.).max(1.);
        let h =
            (78. + if has_file { 26. } else { 0. } + 18. * lines.saturating_sub(1).min(5) as f32)
                .min(max_input);
        let input = Rect::from_min_size(Pos2::new(x, rect.bottom() - 27. - h), Vec2::new(w, h));
        let remaining = (input.top() - header.bottom()).max(0.);
        let card_h = if enroll_height <= remaining {
            enroll_height
        } else if remaining >= 48. {
            48.
        } else {
            0.
        };
        let card = Rect::from_min_max(input.left_top() - Vec2::Y * card_h, input.right_top());
        let messages = Rect::from_min_max(Pos2::new(x, header.bottom()), card.right_top());
        Self {
            header,
            messages,
            card,
            input,
        }
    }
}

fn wrapped(
    p: &egui::Painter,
    text: &str,
    width: f32,
    face: FontId,
    fg: Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.into(), face, fg, width.max(10.));
    for part in &mut job.sections {
        part.format.line_height = Some(18.);
    }
    p.layout_job(job)
}

fn icon_button(ui: &mut Ui, rect: Rect, glyph: char, size: f32, tip: &str) -> Response {
    let response = ui
        .interact(
            rect,
            ui.scope_id().with(("chat-button", tip)),
            Sense::click(),
        )
        .on_hover_text(tip);
    if response.hovered() {
        ui.painter().rect_filled(rect, 4, HOVER());
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph.to_string(),
        font(size),
        if response.hovered() {
            FG_BRIGHT()
        } else {
            FG_DIM()
        },
    );
    response
}

impl VSCodeClone {
    pub(super) fn start_copilot_sign_in(&mut self, ctx: &egui::Context) {
        self.chat_visible = true;
        self.copilot_settings_open = false;
        if self.chat.device_rx.is_some() || self.copilot_auth_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.chat.device_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(crate::copilot::start_github_device_flow());
            ctx.request_repaint();
        });
    }

    pub(super) fn poll_chat(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.chat.device_rx {
            if let Ok(res) = rx.try_recv() {
                self.chat.device_rx = None;
                match res {
                    Ok(info) => {
                        ctx.copy_text(info.user_code.clone());
                        ctx.open_url(egui::OpenUrl::new_tab(&info.verification_uri));
                        self.copilot_device_code = Some((info.user_code, info.verification_uri));
                        self.notify("GitHub device code copied. Paste it into the sign-in page.");
                        let (tx, rx) = mpsc::channel();
                        let ctx = ctx.clone();
                        self.copilot_auth_rx = Some(rx);
                        std::thread::spawn(move || {
                            let _ = tx.send(crate::copilot::poll_github_device_token(
                                &info.device_code,
                                info.interval,
                            ));
                            ctx.request_repaint();
                        });
                    }
                    Err(e) => self.notify(e),
                }
            }
        }
        if let Some(rx) = &self.copilot_auth_rx {
            if let Ok(res) = rx.try_recv() {
                self.copilot_auth_rx = None;
                self.copilot_device_code = None;
                match res {
                    Ok((tok, user)) => {
                        if self.copilot_config.provider != "copilot" {
                            self.copilot_config.provider = "copilot".into();
                            self.copilot_config.model = "gpt-4o".into();
                            self.copilot_config.api_key.clear();
                        }
                        self.copilot_config.github_token = tok;
                        self.copilot_config.github_user = user.clone();
                        if let Err(err) = self.copilot_config.save(config_dir()) {
                            self.notify(format!(
                                "Signed in for this session. Could not save credentials ({err})."
                            ));
                        } else {
                            self.notify(format!("Signed in to GitHub Copilot as @{user}"));
                        }
                    }
                    Err(e) => self.notify(e),
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
        }
        if let Some(rx) = &self.copilot_chat_rx {
            if let Ok(res) = rx.try_recv() {
                self.copilot_chat_rx = None;
                self.copilot_thinking = false;
                self.chat.follow = true;
                match res {
                    Ok(reply) => self.chat_messages.push(("Copilot".into(), reply)),
                    Err(e) => self
                        .chat_messages
                        .push(("Copilot".into(), format!("Error: {e}"))),
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
    }

    pub(super) fn chat_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.chat.menu.is_some() {
            return true;
        }
        if !self.chat_visible || self.zen_mode {
            self.chat.maximized = false;
            return false;
        }
        let focused = ctx.memory(|m| m.has_focus(chat_input_id()));
        if self.chat.maximized
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.chat.maximized = false;
            return true;
        }
        if focused
            && !self.command_palette
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.editor_focus_request = true;
            self.chat_focus_request = false;
            ctx.memory_mut(|m| m.stop_text_input());
            return true;
        }
        if focused || self.copilot_settings_open {
            // Standard text editing shortcuts belong to the input that owns focus.
            return !ctx.input(|i| {
                i.modifiers.ctrl
                    && (i.key_pressed(Key::P)
                        || i.key_pressed(Key::B)
                        || i.key_pressed(Key::J)
                        || i.key_pressed(Key::N)
                        || i.key_pressed(Key::I))
            });
        }
        false
    }

    fn chat_tab(&self) -> Option<&EditorTab> {
        let tab = match self.chat.context {
            Context::Off => None,
            Context::Attached(id) => self
                .tabs
                .iter()
                .chain(self.grid.other_tabs())
                .find(|t| t.view_id == id),
            Context::Current => self.tabs.get(self.active_tab),
        };
        tab.filter(|t| {
            t.editable() && t.image.is_none() && t.markdown_mode == tabs::MarkdownMode::Source
        })
    }

    pub(super) fn attach_chat_tab(&mut self, index: usize) {
        if let Some(tab) = self.tabs.get(index).filter(|t| t.editable()) {
            self.chat.context = Context::Attached(tab.view_id);
            self.focus_chat();
        }
    }

    pub(super) fn file_context(&self) -> Option<(String, String)> {
        // A restricted workspace only sends a file deliberately attached to the message.
        if !self.workspace_trusted && !matches!(self.chat.context, Context::Attached(_)) {
            return None;
        }
        let tab = self.chat_tab()?;
        if tab.notebook_editor() {
            let book = tab.notebook.as_ref()?;
            return Some((
                format!("{} • Cell {}", tab.title, book.number()),
                book.source().chars().take(6000).collect(),
            ));
        }
        Some((tab.title.clone(), tab.content.chars().take(6000).collect()))
    }

    fn new_chat(&mut self) {
        self.chat_messages.clear();
        self.chat_input.clear();
        self.copilot_chat_rx = None;
        self.copilot_thinking = false;
        self.chat.context = Context::Current;
        self.copilot_settings_open = false;
        self.focus_chat();
    }

    fn generate_instructions(&mut self) {
        self.chat_input="Draft an AGENTS.md for this project. Include setup instructions, coding conventions and how to run tests.".into();
        self.focus_chat();
    }

    fn send_copilot_prompt(&mut self, prompt: String) {
        if prompt.trim().starts_with("/mcp ") && !self.workspace_trusted {
            self.trust_dialog_open = true;
            self.chat_input = prompt;
            return;
        }
        self.chat.follow = true;
        if prompt.trim().is_empty() || self.copilot_thinking {
            return;
        }
        self.chat_messages.push(("You".into(), prompt.clone()));
        if let Some(rest) = prompt.trim().strip_prefix("/mcp ") {
            let mut parts = rest.splitn(3, char::is_whitespace);
            let server = parts.next().unwrap_or("");
            let tool = parts.next().unwrap_or("");
            let args_raw = parts.next().unwrap_or("{}").trim();
            if server.is_empty() || tool.is_empty() {
                self.chat_messages.push((
                    "MCP".into(),
                    "Usage: `/mcp <server> <tool> {\"arg\": \"value\"}`".into(),
                ));
                return;
            }
            let _ = self.mcp_manager.start_all(&self.workspace);
            let args: serde_json::Value =
                serde_json::from_str(if args_raw.is_empty() { "{}" } else { args_raw })
                    .unwrap_or_else(|_| serde_json::json!({}));
            match self.mcp_manager.call_tool(server, tool, args) {
                Ok(out) => self
                    .chat_messages
                    .push((format!("MCP:{server}/{tool}"), out)),
                Err(err) => self.chat_messages.push(("MCP Error".into(), err)),
            }
            return;
        }
        if !self.copilot_config.is_configured() {
            self.chat_messages.push(("Copilot".into(), "Click 'Sign In' for GitHub Copilot or 'Add Models' to configure OpenAI, Anthropic, Ollama, or a custom endpoint.".into()));
            return;
        }
        let cfg = self.copilot_config.clone();
        let mut history = self.chat_messages.clone();
        if let Some((_, question)) = history.last_mut() {
            *question = format!("{}\n\n{question}", self.chat.mode.instruction());
        }
        let file_ctx = self.file_context();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::copilot::send_chat_completion(
                &cfg, &history, file_ctx,
            ));
        });
        self.copilot_chat_rx = Some(rx);
        self.copilot_thinking = true;
    }

    fn chat_menu(&mut self, ctx: &egui::Context, menu: Menu, anchor: Pos2) {
        self.chat.menu = Some((menu, anchor));
        self.mark_popup_open(ctx);
    }

    pub(super) fn draw_chat_menu(&mut self, ui: &mut Ui, root: Rect) {
        let Some((menu, pos)) = self.chat.menu else {
            return;
        };
        let has_file = self.tabs.get(self.active_tab).is_some_and(|t| t.editable());
        let items: Vec<controls::MenuItem<'_>> = match menu {
            Menu::New => vec![
                ("New Chat", "new", "", true),
                ("New Chat with Current File", "new-file", "", has_file),
            ],
            Menu::More => vec![
                ("New Chat", "new", "", true),
                ("Manage Models…", "models", "", true),
                ("Generate Agent Instructions", "instructions", "", true),
                ("", "sep", "", false),
                (
                    "Copy Conversation",
                    "copy",
                    "",
                    !self.chat_messages.is_empty(),
                ),
                ("Chat Settings", "settings", "", true),
                ("Hide Chat", "close", "Ctrl+Alt+B", true),
            ],
            Menu::Context => vec![
                ("Attach Current File", "attach", "", has_file),
                ("Follow Active Editor", "auto", "", true),
                ("Remove File Context", "none", "", true),
            ],
            Menu::Mode => [Mode::Agent, Mode::Ask, Mode::Plan, Mode::Edit]
                .into_iter()
                .map(|m| {
                    (
                        m.name(),
                        m.name(),
                        if self.chat.mode == m { "✓" } else { "" },
                        true,
                    )
                })
                .collect(),
            Menu::Tools => vec![
                ("Manage Models…", "models", "", true),
                ("Configure MCP Tools…", "mcp", "", true),
                ("Generate Agent Instructions", "instructions", "", true),
            ],
        };
        if let Some(action) = controls::context_menu(
            ui,
            root,
            pos,
            "chat-actions",
            &items,
            self.popup_opening_this_frame(ui.ctx()),
        ) {
            self.chat.menu = None;
            match action {
                "new" => self.new_chat(),
                "new-file" => {
                    self.new_chat();
                    self.attach_chat_tab(self.active_tab);
                }
                "copy" => ui.ctx().copy_text(
                    self.chat_messages
                        .iter()
                        .map(|(role, text)| format!("{role}\n{text}"))
                        .collect::<Vec<_>>()
                        .join("\n\n"),
                ),
                "models" => self.copilot_settings_open = true,
                "instructions" => self.generate_instructions(),
                "settings" => {
                    self.open_settings();
                    self.settings.query = "chat".into();
                }
                "close" => {
                    self.chat_visible = false;
                    self.chat.maximized = false;
                }
                "attach" => self.attach_chat_tab(self.active_tab),
                "auto" => self.chat.context = Context::Current,
                "none" => self.chat.context = Context::Off,
                "mcp" => self.show_picker(">MCP"),
                _ => {
                    if let Some(mode) = [Mode::Agent, Mode::Ask, Mode::Plan, Mode::Edit]
                        .into_iter()
                        .find(|m| m.name() == action)
                    {
                        self.chat.mode = mode;
                        self.focus_chat();
                    }
                }
            }
        }
    }

    fn chat_header(&mut self, ui: &mut Ui, header: Rect) {
        let p = ui.painter().clone();
        let top = CornerRadius {
            nw: 7,
            ne: 7,
            sw: 0,
            se: 0,
        };
        p.rect_filled(header, top, tab_bar_bg());
        let tab = Rect::from_min_size(header.min + Vec2::splat(1.), Vec2::new(61., TAB_H - 1.));
        p.rect_filled(tab, top, sidebar_bg());
        p.text(
            header.left_center() + Vec2::new(17., -2.),
            Align2::LEFT_CENTER,
            "Chat",
            font(13.),
            FG_BRIGHT(),
        );
        let max = self.chat.maximized;
        for (i, (dx, glyph, size, tip)) in [
            (117., icons::ADD, 16., "New Chat"),
            (100., icons::CHEVRON_DOWN, 11., "New Chat Options"),
            (77., icons::ELLIPSIS, 15., "More Actions…"),
            (
                42.,
                if max {
                    icons::SCREEN_NORMAL
                } else {
                    icons::SCREEN_FULL
                },
                15.,
                if max {
                    "Restore Secondary Side Bar"
                } else {
                    "Maximize Secondary Side Bar"
                },
            ),
            (16., icons::CLOSE, 16., "Hide Chat (Ctrl+Alt+B)"),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::from_center_size(
                header.right_center() - Vec2::new(dx, 0.),
                Vec2::new(if i < 2 { 17. } else { 22. }, 22.),
            );
            if r.left() < tab.right() {
                continue;
            }
            if icon_button(ui, r, glyph, size, tip).clicked() {
                match i {
                    0 => self.new_chat(),
                    1 => self.chat_menu(ui.ctx(), Menu::New, r.left_bottom()),
                    2 => self.chat_menu(ui.ctx(), Menu::More, r.left_bottom()),
                    3 => {
                        self.chat.maximized = !max;
                        self.focus_chat();
                    }
                    _ => {
                        self.chat_visible = false;
                        self.chat.maximized = false;
                        self.editor_focus_request = true;
                    }
                }
            }
        }
        p.line_segment(
            [
                header.right_center() - Vec2::new(57.5, 8.),
                header.right_center() - Vec2::new(57.5, -8.),
            ],
            Stroke::new(1., INPUT_BORDER()),
        );
    }

    fn chat_intro(&mut self, ui: &mut Ui, area: Rect) {
        if area.height() < 88. || area.width() < 155. {
            return;
        }
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        let x = area.center().x.round();
        let y = (area.center().y - 56.).round();
        if area.height() >= 132. {
            p.text(
                Pos2::new(x, y),
                Align2::CENTER_CENTER,
                icons::CHAT_SPARKLE.to_string(),
                font(40.),
                FG_DIM(),
            );
        }
        let y = if area.height() >= 132. {
            y + 57.
        } else {
            area.center().y - 27.
        };
        let heading = match self.chat.mode {
            Mode::Agent => "Build with Agent",
            Mode::Ask => "Ask about your code",
            Mode::Plan => "Plan your changes",
            Mode::Edit => "Edit your code",
        };
        p.text(
            Pos2::new(x, y),
            Align2::CENTER_CENTER,
            heading,
            bold(13.),
            FG(),
        );
        if area.width() >= 205. {
            p.text(
                Pos2::new(x, y + 24.),
                Align2::CENTER_CENTER,
                "AI responses may be inaccurate",
                font(12.),
                FG_DIM(),
            );
        }
        let title = "Generate Agent Instructions";
        let link_w = text_width(&p, title, font(12.));
        let after = " to onboard";
        let wide = area.width() >= link_w + text_width(&p, after, font(12.));
        let left = x - 0.5
            * (link_w
                + if wide {
                    text_width(&p, after, font(12.))
                } else {
                    0.
                });
        let line = y + if area.width() >= 205. { 42. } else { 24. };
        let link = Rect::from_min_size(Pos2::new(left, line - 9.), Vec2::new(link_w, 18.));
        let resp = Self::hover_response(ui, link, "generate-agent-instructions")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        p.text(
            link.left_center(),
            Align2::LEFT_CENTER,
            title,
            font(12.),
            LINK(),
        );
        if wide {
            p.text(
                link.right_center(),
                Align2::LEFT_CENTER,
                after,
                font(12.),
                FG_DIM(),
            );
            p.text(
                Pos2::new(x, line + 18.),
                Align2::CENTER_CENTER,
                "AI onto your codebase.",
                font(12.),
                FG_DIM(),
            );
        }
        if resp.hovered() {
            hline(&p, link, link.bottom() - 2., LINK());
        }
        if resp.clicked() {
            self.generate_instructions();
        }
    }
    fn model_settings(&mut self, ui: &mut Ui, rect: Rect) {
        let width = (rect.width() - 16.).clamp(100., 510.);
        let mut draft = self
            .chat
            .config
            .take()
            .unwrap_or_else(|| self.copilot_config.clone());
        let mut save = false;
        let mut close = false;
        let mut sign_in = false;
        let view = Rect::from_center_size(rect.center(), Vec2::new(width, rect.height().max(1.)));
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("model-setup")
                .max_rect(view)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(view));
                ui.spacing_mut().item_spacing = Vec2::new(4., 7.);
                egui::ScrollArea::vertical()
                    .id_salt("model-settings")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_space(6.);
                        ui.label(
                            egui::RichText::new("Manage Models")
                                .font(bold(14.))
                                .color(FG_BRIGHT()),
                        );
                        let available = ui.available_width();
                        ui.label(
                            egui::RichText::new("Provider")
                                .font(font(12.))
                                .color(FG_DIM()),
                        );
                        let providers = [
                            ("copilot", "GitHub Copilot"),
                            ("openai", "OpenAI"),
                            ("anthropic", "Anthropic"),
                            ("ollama", "Ollama"),
                            ("custom", "OpenAI-compatible"),
                        ];
                        let provider = draft.provider.clone();
                        let selected = providers
                            .iter()
                            .find(|(id, _)| *id == provider)
                            .map_or("Select a provider", |(_, name)| *name);
                        ui.visuals_mut().override_text_color = Some(FG());
                        ui.visuals_mut().widgets.inactive.weak_bg_fill = EDITOR_BG();
                        ui.visuals_mut().widgets.inactive.bg_stroke =
                            Stroke::new(1., INPUT_BORDER());
                        egui::ComboBox::from_id_salt("provider")
                            .width(available)
                            .selected_text(selected)
                            .show_ui(ui, |ui| {
                                for (id, name) in providers {
                                    ui.selectable_value(&mut draft.provider, id.to_owned(), name);
                                }
                            });
                        if provider != draft.provider {
                            switch_provider(&mut draft, &self.copilot_config);
                        }
                        provider_input(ui, "Model", &mut draft.model, false);
                        match draft.provider.as_str() {
                            "copilot" => {
                                let label = if draft.github_token.is_empty() {
                                    "Sign in with GitHub"
                                } else {
                                    "Reauthenticate with GitHub"
                                };
                                if ui
                                    .add_sized([available, 28.], egui::Button::new(label))
                                    .clicked()
                                {
                                    sign_in = true;
                                }
                            }
                            "ollama" => {
                                provider_input(ui, "Endpoint URL", &mut draft.base_url, false)
                            }
                            "custom" => {
                                provider_input(ui, "Endpoint URL", &mut draft.base_url, false);
                                provider_input(ui, "API Key", &mut draft.api_key, true);
                            }
                            _ => provider_input(ui, "API Key", &mut draft.api_key, true),
                        }
                        ui.add_space(6.);
                        ui.horizontal(|ui| {
                            let w = (available - 6.) * 0.5;
                            let text = egui::RichText::new("Save")
                                .font(font(12.))
                                .color(Color32::WHITE);
                            save = ui
                                .add_sized([w, 27.], egui::Button::new(text).fill(BUTTON()))
                                .clicked();
                            close = ui
                                .add_sized([w, 27.], egui::Button::new("Cancel"))
                                .clicked();
                        });
                    });
            },
        );
        if sign_in {
            self.start_copilot_sign_in(ui.ctx());
            return;
        }
        if save {
            if draft.model.trim().is_empty() {
                self.notify("Enter a model name.");
                self.chat.config = Some(draft);
                return;
            }
            if matches!(draft.provider.as_str(), "ollama" | "custom")
                && !draft.base_url.starts_with("http://")
                && !draft.base_url.starts_with("https://")
            {
                self.notify("Enter an HTTP or HTTPS endpoint URL.");
                self.chat.config = Some(draft);
                return;
            }
            if let Err(err) = draft.save(config_dir()) {
                self.notify(format!("Could not save model settings ({err})."));
                self.chat.config = Some(draft);
                return;
            }
            self.copilot_config = draft;
            self.copilot_settings_open = false;
            self.focus_chat();
        } else if close || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.copilot_settings_open = false;
        } else {
            self.chat.config = Some(draft);
        }
    }

    fn chat_history(&mut self, ui: &mut Ui, area: Rect) {
        let mut insert = None;
        let mut run = None;
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("chat-messages")
                .max_rect(area.shrink(4.))
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.set_clip_rect(area.intersect(ui.clip_rect()));
                ui.spacing_mut().item_spacing = Vec2::new(6., 8.);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for (i, (role, text)) in self.chat_messages.iter().enumerate() {
                            let me = role == "You";
                            ui.push_id(i, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(role).font(bold(12.)).color(if me {
                                            LINK()
                                        } else {
                                            FG_BRIGHT()
                                        }),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("Copy").clicked() {
                                            ui.ctx().copy_text(text.clone());
                                        }
                                        if !me {
                                            let block = fenced_code(text);
                                            if ui.small_button("Insert").clicked() {
                                                insert = Some(block.unwrap_or(text).to_owned());
                                            }
                                            if let Some(code) = block {
                                                if self.workspace_trusted
                                                    && ui.available_width() > 40.
                                                    && ui.small_button("Run…").clicked()
                                                {
                                                    run = Some(code.to_string());
                                                }
                                            }
                                        }
                                    });
                                });
                                let response = ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(text).font(font(13.)).color(FG()),
                                    )
                                    .selectable(true)
                                    .wrap(),
                                );
                                if self.chat.follow && i + 1 == self.chat_messages.len() {
                                    response.scroll_to_me(Some(Align::Max));
                                }
                                ui.add_space(8.);
                            });
                        }
                        if self.copilot_thinking {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Thinking…");
                            });
                        }
                    });
            },
        );
        self.chat.follow = false;
        if let Some(code) = insert {
            if let Some(tab) = self.tabs.get_mut(self.active_tab).filter(|t| t.editable()) {
                let at = byte_index_at(&tab.content, tab.cursor_line, tab.cursor_col);
                let index = tab.content[..at].chars().count() + code.chars().count();
                tab.content.insert_str(at, &code);
                (tab.cursor_line, tab.cursor_col) = line_col_at_char(&tab.content, index);
                tab.preview = false;
                self.editor_cursor_restore = true;
                self.editor_focus_request = true;
                self.last_edit_at = Some(std::time::Instant::now());
            } else {
                self.notify("Open an editable text file to insert this response.");
            }
        }
        if let Some(code) = run {
            self.chat.pending_run = Some(code);
        }
    }

    fn preview_snippet(&mut self, ui: &mut Ui, area: Rect) {
        let Some(command) = self.chat.pending_run.as_ref() else {
            return;
        };
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(area.shrink(6.))
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.set_clip_rect(area.intersect(ui.clip_rect()));
                ui.add_space(5.);
                ui.label(
                    egui::RichText::new("Run this in the terminal?")
                        .font(bold(13.))
                        .color(FG()),
                );
                egui::ScrollArea::both()
                    .max_height((area.height() - 90.).max(18.))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(command)
                                .font(mono(12.))
                                .color(EDITOR_FG()),
                        );
                    });
            },
        );
        let cancel = Rect::from_min_size(
            area.left_bottom() + Vec2::new(6., -36.),
            Vec2::new(82., 26.),
        );
        let confirm = Rect::from_min_size(
            area.right_bottom() - Vec2::new(88., 36.),
            Vec2::new(82., 26.),
        );
        if Self::text_button(ui, cancel, "Cancel", "cancel-run", false)
            || ui.input(|i| i.key_pressed(Key::Escape))
        {
            self.chat.pending_run = None;
        } else if Self::text_button(ui, confirm, "Run", "confirm-run", true) {
            if let Some(code) = self
                .chat
                .pending_run
                .take()
                .filter(|_| self.workspace_trusted)
            {
                self.panel_visible = true;
                self.bottom_tab = 3;
                self.terminal_focused = true;
                self.terminal_explicitly_closed = false;
                self.terminal_write_line(&code);
            }
        }
    }

    fn draw_composer(&mut self, ui: &mut Ui, input: Rect, card: Rect, has_file: bool) {
        if input.width() < 120. || input.height() < 48. {
            return;
        }
        let p = ui.painter().with_clip_rect(input.intersect(ui.clip_rect()));
        let editor_id = chat_input_id();
        let focused = ui.memory(|m| m.has_focus(editor_id)) || self.chat_focus_request;
        let stroke = if focused {
            controls::focus_border()
        } else {
            INPUT_BORDER()
        };
        let corner = if card.height() > 0. {
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: 8,
                se: 8,
            }
        } else {
            CornerRadius::same(8)
        };
        p.rect_filled(input, corner, themed("input.background", BG()));
        p.rect_stroke(input, corner, Stroke::new(1., stroke), StrokeKind::Inside);
        let has_file = has_file && input.height() >= 99.;
        if has_file {
            if let Some(tab) = self.chat_tab() {
                let name =
                    if let Some(book) = tab.notebook.as_deref().filter(|_| tab.notebook_editor()) {
                        format!("{} • Cell {}", tab.title, book.number())
                    } else {
                        tab.title.clone()
                    };
                let width =
                    (text_width(&p, &name, font(11.)).ceil() + 44.).min(input.width() - 15.);
                let chip =
                    Rect::from_min_size(input.min + Vec2::new(7., 7.), Vec2::new(width, 20.));
                let attached = matches!(self.chat.context, Context::Attached(_));
                let tip = if !attached && !self.workspace_trusted {
                    "Attach to explicitly include this file in Restricted Mode"
                } else {
                    "Manage file context"
                };
                let resp = Self::hover_response(ui, chip, "context-file").on_hover_text(tip);
                if resp.hovered() || attached {
                    p.rect_filled(chip, 3, HOVER());
                }
                if attached {
                    p.rect_stroke(chip, 3, Stroke::new(1., INPUT_BORDER()), StrokeKind::Inside);
                } else {
                    for edge in [
                        [chip.left_top(), chip.right_top()],
                        [chip.left_bottom(), chip.right_bottom()],
                        [chip.left_top(), chip.left_bottom()],
                        [chip.right_top(), chip.right_bottom()],
                    ] {
                        p.extend(egui::Shape::dashed_line(
                            &edge,
                            Stroke::new(1., BORDER()),
                            3.,
                            3.,
                        ));
                    }
                }
                p.text(
                    chip.left_center() + Vec2::new(10., 0.),
                    Align2::CENTER_CENTER,
                    if attached { icons::CLOSE } else { icons::ADD }.to_string(),
                    font(14.),
                    FG_DIM(),
                );
                self.file_icons.paint(
                    &p,
                    chip.left_center() + Vec2::new(27., 0.),
                    tab.title.as_str(),
                    16.,
                );
                let left = if self.file_icons.enabled() { 39. } else { 20. };
                styled_label(
                    &p,
                    Rect::from_min_max(chip.min + Vec2::new(left, -1.), chip.max - Vec2::Y),
                    &name,
                    font(11.),
                    FG_DIM(),
                    !attached,
                );
                if resp.clicked() {
                    self.chat.context = if attached {
                        Context::Off
                    } else {
                        Context::Attached(tab.view_id)
                    };
                }
            }
        }
        let area = Rect::from_min_max(
            input.min + Vec2::new(11., if has_file { 39. } else { 13. }),
            input.max - Vec2::new(10., 35.),
        );
        let mut send = focused
            && self.chat.menu.is_none()
            && ui.input_mut(|i| controls::take_plain_key(i, Key::Enter));
        let mut has_focus = false;
        if area.is_positive() {
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt("chat-composer")
                    .max_rect(area)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    ui.set_clip_rect(area.intersect(ui.clip_rect()));
                    egui::ScrollArea::vertical()
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let response = ui.add(
                                egui::TextEdit::multiline(&mut self.chat_input)
                                    .id(editor_id)
                                    .frame(Frame::NONE)
                                    .margin(Margin::ZERO)
                                    .font(font(13.))
                                    .text_color(FG())
                                    .hint_text(
                                        egui::RichText::new("Chat with Copilot")
                                            .font(font(13.))
                                            .color(FG()),
                                    )
                                    .desired_rows(1)
                                    .desired_width(area.width())
                                    .return_key(egui::KeyboardShortcut::new(
                                        egui::Modifiers::SHIFT,
                                        Key::Enter,
                                    )),
                            );
                            if self.chat_focus_request {
                                response.request_focus();
                                self.chat_focus_request = false;
                            }
                            has_focus = response.has_focus();
                        });
                },
            );
        }
        if has_focus {
            self.terminal_focused = false;
            self.editor_focused = false;
            self.explorer.focused = false;
        }
        let y = input.bottom() - 18.;
        let button = |x| Rect::from_center_size(Pos2::new(x, y), Vec2::splat(22.));
        let context = button(input.left() + 17.);
        if icon_button(ui, context, icons::ADD, 14., "Add Context…").clicked() {
            self.chat_menu(ui.ctx(), Menu::Context, context.left_top());
        }
        let action = button(input.right() - 18.);
        let enabled = !self.chat_input.trim().is_empty() || self.copilot_thinking;
        let resp =
            Self::hover_response(ui, action, "send-chat").on_hover_text(if self.copilot_thinking {
                "Stop waiting for response"
            } else {
                "Send (Enter)"
            });
        if enabled {
            Self::paint_hover(ui, &resp, action, 4, 0x18);
        }
        let glyph = if self.copilot_thinking {
            icons::DEBUG_STOP
        } else {
            icons::ARROW_UP
        };
        p.text(
            action.center(),
            Align2::CENTER_CENTER,
            glyph.to_string(),
            font(15.),
            if enabled { FG() } else { FG_DISABLED() },
        );
        if resp.clicked() {
            if self.copilot_thinking {
                self.copilot_thinking = false;
                self.copilot_chat_rx = None;
            } else {
                send = true;
            }
        }
        let mut right = action.left() - 4.;
        if input.width() >= 240. {
            let mic = button(input.right() - 44.);
            let voice = icon_button(ui, mic, icons::MIC, 14., "Start Voice Chat");
            if voice.clicked()
                && !self
                    .extension_host
                    .execute_command("workbench.action.chat.startVoiceChat")
            {
                self.notify("Voice chat requires a speech extension.");
            }
            right = mic.left() - 4.;
        }
        if input.width() >= 215. {
            let tools = button(right - 11.);
            if icon_button(ui, tools, icons::EXTENSIONS, 14., "Configure Tools…").clicked() {
                self.chat_menu(ui.ctx(), Menu::Tools, tools.left_top());
            }
            right = tools.left() - 4.;
        }
        let detailed = input.width() >= 210.;
        let mode = Rect::from_min_size(
            Pos2::new(input.left() + 34., y - 11.),
            Vec2::new(if detailed { 61. } else { 23. }, 22.),
        );
        let response =
            Self::hover_response(ui, mode, "chat-mode").on_hover_text("Select chat mode");
        Self::paint_hover(ui, &response, mode, 3, 0x15);
        p.text(
            mode.left_center() + Vec2::new(11., 0.),
            Align2::CENTER_CENTER,
            icons::AGENT.to_string(),
            font(13.),
            FG_DIM(),
        );
        if detailed {
            p.text(
                mode.left_center() + Vec2::new(23., -1.),
                Align2::LEFT_CENTER,
                self.chat.mode.name(),
                font(11.),
                FG_DIM(),
            );
        }
        if response.clicked() {
            self.chat_menu(ui.ctx(), Menu::Mode, mode.left_top());
        }
        let models = Rect::from_min_max(mode.right_top(), Pos2::new(right, y + 11.));
        let model_name = if self.copilot_config.is_configured() {
            self.copilot_config.model.as_str()
        } else {
            "Models"
        };
        if models.is_positive() {
            let resp =
                Self::hover_response(ui, models, "chat-models").on_hover_text("Manage Models…");
            Self::paint_hover(ui, &resp, models, 3, 0x16);
            label(
                &p,
                Rect::from_min_max(models.min + Vec2::new(10., -1.), models.max - Vec2::Y),
                model_name,
                font(11.),
                FG_DIM(),
            );
            if resp.clicked() {
                self.copilot_settings_open = !self.copilot_settings_open;
            }
        }
        if send && !self.copilot_thinking && !self.chat_input.trim().is_empty() {
            let prompt = std::mem::take(&mut self.chat_input);
            self.send_copilot_prompt(prompt.trim().into());
            self.chat_focus_request = true;
        }
    }
    pub(super) fn draw_chat(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let radius = CornerRadius::same(FLOATING_PANEL_RADIUS);
        p.rect_filled(rect, radius, sidebar_bg());
        if rect.width() < 135. || rect.height() < 108. {
            return;
        }
        let has_file = self.chat_tab().is_some();
        let show_card = !self.copilot_config.is_configured()
            && !self.copilot_settings_open
            && self.copilot_device_code.is_none()
            && self.chat.device_rx.is_none();
        let text_width = (rect.width() - 26.).min(820.) - 48.;
        let heading = wrapped(
            &p,
            "Choose how you want to use Copilot.",
            text_width,
            bold(12.),
            FG(),
        );
        let body = wrapped(
            &p,
            "Sign in to use GitHub Copilot models, or add a model with your own API key.",
            text_width,
            font(12.),
            FG_DIM(),
        );
        let card_h = if show_card {
            heading.size().y + body.size().y + 59.
        } else {
            0.
        };
        let lines = if self.chat_input.is_empty() {
            1
        } else {
            p.layout(
                self.chat_input.clone(),
                font(13.),
                FG(),
                (rect.width() - 47.).min(799.),
            )
            .rows
            .len()
        };
        let layout = ChatLayout::measure(rect, has_file, card_h, lines);
        let ChatLayout {
            header,
            messages,
            card,
            input,
        } = layout;
        self.chat_header(ui, header);
        if !self.copilot_settings_open {
            self.chat.config = None;
        }
        if messages.is_positive() {
            if self.copilot_settings_open {
                self.model_settings(ui, messages);
            } else if self.chat.pending_run.is_some() {
                self.preview_snippet(ui, messages);
            } else if self.chat.device_rx.is_some() {
                p.text(
                    messages.center(),
                    Align2::CENTER_CENTER,
                    "Connecting to GitHub…",
                    font(13.),
                    FG_DIM(),
                );
            } else if let Some((code, uri)) = self.copilot_device_code.clone() {
                let center = messages.center();
                p.text(
                    center - Vec2::Y * 65.,
                    Align2::CENTER_CENTER,
                    "Sign in with GitHub",
                    bold(14.),
                    FG(),
                );
                p.text(
                    center - Vec2::Y * 34.,
                    Align2::CENTER_CENTER,
                    "Copy this device code",
                    font(12.),
                    FG_DIM(),
                );
                let copy = Rect::from_center_size(center, Vec2::new(150., 30.));
                if Self::text_button(ui, copy, &code, "copy-device-code", false) {
                    ui.ctx().copy_text(code);
                }
                let link = copy.translate(Vec2::Y * 40.);
                if Self::text_button(ui, link, "Open GitHub", "gh-auth", true) {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(uri));
                }
                if Self::text_button(
                    ui,
                    copy.translate(Vec2::Y * 80.),
                    "Cancel",
                    "gh-cancel",
                    false,
                ) {
                    self.copilot_auth_rx = None;
                    self.copilot_device_code = None;
                }
            } else if self.chat_messages.is_empty() {
                self.chat_intro(ui, messages);
            } else {
                self.chat_history(ui, messages);
            }
        }
        if card.is_positive() {
            let round = CornerRadius {
                nw: 8,
                ne: 8,
                sw: 0,
                se: 0,
            };
            let fill = if BG() == THEME_2026_DARK.bg {
                Color32::from_rgb(32, 37, 40)
            } else {
                mix(sidebar_bg(), ACCENT(), 0.035)
            };
            let focused = ui.memory(|m| m.has_focus(chat_input_id())) || self.chat_focus_request;
            p.rect_filled(card, round, fill);
            p.rect_stroke(
                card,
                round,
                Stroke::new(
                    1.,
                    if focused {
                        controls::focus_border()
                    } else {
                        INPUT_BORDER()
                    },
                ),
                StrokeKind::Inside,
            );
            if card.height() > 50. {
                p.text(
                    card.min + Vec2::new(21., 22.),
                    Align2::CENTER_CENTER,
                    icons::INFO.to_string(),
                    font(16.),
                    FG_DIM(),
                );
                let h = heading.size().y;
                p.galley(card.min + Vec2::new(35., 12.), heading, FG());
                p.galley(card.min + Vec2::new(35., 14. + h), body, FG_DIM());
            }
            let sign = Rect::from_min_size(
                card.right_bottom() - Vec2::new(77., 36.),
                Vec2::new(64., 24.),
            );
            if Self::text_button(ui, sign, "Sign In", "chat-card-sign", true) {
                self.start_copilot_sign_in(ui.ctx());
            }
            let add = sign
                .translate(Vec2::new(-79., 0.))
                .expand2(Vec2::new(9., 0.));
            if card.contains_rect(add) {
                let resp = Self::hover_response(ui, add, "add-models");
                Self::paint_hover(ui, &resp, add, 4, 0x12);
                p.text(
                    add.center() - Vec2::Y,
                    Align2::CENTER_CENTER,
                    "Add Models",
                    font(11.),
                    if resp.hovered() {
                        FG_BRIGHT()
                    } else {
                        FG_DIM()
                    },
                );
                if resp.clicked() {
                    self.copilot_settings_open = true;
                }
            }
        }
        self.draw_composer(ui, input, card, has_file);
        let footer = Rect::from_min_size(
            input.left_bottom() + Vec2::new(4., 3.),
            Vec2::new(input.width() - 8., 22.),
        );
        let text = if self.copilot_config.github_user.is_empty() {
            "Copilot".into()
        } else {
            format!("Copilot (@{})", self.copilot_config.github_user)
        };
        let end = (footer.left() + 35. + controls::text_width(&p, &text, font(11.)))
            .min(footer.right() - 12.);
        let resp = Self::hover_response(
            ui,
            Rect::from_min_max(footer.min, Pos2::new(end + 11., footer.bottom())),
            "chat-provider",
        )
        .on_hover_text("Manage Models…");
        p.text(
            footer.left_center() + Vec2::new(12., 1.),
            Align2::CENTER_CENTER,
            icons::COPILOT.to_string(),
            font(13.),
            FG_DIM(),
        );
        label(
            &p,
            Rect::from_min_max(
                footer.min + Vec2::new(24., -1.),
                Pos2::new(end - 5., footer.bottom() - 1.),
            ),
            &text,
            font(11.),
            FG_DIM(),
        );
        p.text(
            Pos2::new(end + 5., footer.center().y + 1.),
            Align2::CENTER_CENTER,
            icons::RADIO_TOWER.to_string(),
            font(12.),
            FG_DIM(),
        );
        if resp.clicked() {
            self.copilot_settings_open = !self.copilot_settings_open;
        }
        p.rect_stroke(rect, radius, Stroke::new(1., BORDER()), StrokeKind::Inside);
    }
}

fn chat_input_id() -> egui::Id {
    egui::Id::unique("workbench-chat-input")
}

fn provider_input(ui: &mut Ui, title: &str, value: &mut String, password: bool) {
    ui.label(egui::RichText::new(title).font(font(12.)).color(FG_DIM()));
    ui.add(
        egui::TextEdit::singleline(value)
            .password(password)
            .font(font(12.))
            .text_color(FG())
            .desired_width(ui.available_width())
            .margin(Margin::symmetric(6, 5)),
    );
}

fn switch_provider(draft: &mut CopilotConfig, saved: &CopilotConfig) {
    if draft.provider == saved.provider {
        draft.clone_from(saved);
        return;
    }
    draft.api_key.clear();
    let (model, endpoint) = match draft.provider.as_str() {
        "openai" => ("gpt-4o-mini", "https://api.openai.com/v1/chat/completions"),
        "anthropic" => (
            "claude-3-5-sonnet-20241022",
            "https://api.anthropic.com/v1/messages",
        ),
        "ollama" => ("llama3.2", "http://localhost:11434/v1/chat/completions"),
        "custom" => ("", ""),
        _ => ("gpt-4o", ""),
    };
    draft.model = model.into();
    draft.base_url = endpoint.into();
}

fn fenced_code(text: &str) -> Option<&str> {
    let fence = "\u{60}\u{60}\u{60}";
    let (_, start) = text.split_once(fence)?;
    let (_, body) = start.split_once('\n')?;
    let (code, _) = body.split_once(fence)?;
    let code = code.trim_end();
    (!code.is_empty()).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enrollment_and_input_match_reference_bounds() {
        let area = Rect::from_min_max(Pos2::new(1144., 61.), Pos2::new(1435., 868.));
        let layout = ChatLayout::measure(area, true, 149., 1);
        assert_eq!(layout.input.top(), 737.);
        assert_eq!(layout.card.top(), 588.);
        assert_eq!(layout.input.bottom(), 841.);
        let other = ChatLayout::measure(area, false, 149., 1);
        assert_eq!(other.card.top(), 614.);
    }
    #[test]
    fn multi_line_composer_never_overlaps_header_or_card() {
        for h in [152., 230., 452., 807., 1152.] {
            let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(292., h));
            for lines in 1..14 {
                let layout = ChatLayout::measure(area, true, 185., lines);
                assert!(layout.header.bottom() <= layout.messages.top());
                assert!(layout.messages.bottom() <= layout.card.top());
                assert!(layout.card.bottom() <= layout.input.top());
                assert!(layout.input.bottom() <= area.bottom());
            }
        }
    }

    #[test]
    fn provider_switch_does_not_send_previous_key_to_new_endpoint() {
        let cfg = CopilotConfig {
            provider: "openai".into(),
            api_key: "example".into(),
            ..Default::default()
        };
        let mut draft = cfg.clone();
        draft.provider = "custom".into();
        switch_provider(&mut draft, &cfg);
        assert!(draft.api_key.is_empty());
        assert!(draft.base_url.is_empty());
    }
    #[test]
    fn terminal_action_only_appears_for_complete_code_blocks() {
        let ticks = "\u{60}\u{60}\u{60}";
        assert_eq!(
            fenced_code(&format!("Here:\n{ticks}sh\necho hi\n{ticks}")),
            Some("echo hi")
        );
        assert_eq!(fenced_code("prose"), None);
        assert_eq!(fenced_code(&format!("{ticks}sh\nincomplete")), None);
    }
}
