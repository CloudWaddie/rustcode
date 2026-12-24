//! The toast and Notification Center are two views of the same messages.
//! Hiding a toast keeps its actions available. Dismissal settles its request.
use super::*;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
mod view;

#[derive(Eq, PartialEq, Clone, Copy)]
enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Default)]
struct Progress {
    title: String,
    fraction: Option<f32>,
    cancellable: bool,
    cancelled: bool,
    window: bool,
}

struct Notice {
    key: u64,
    owner: String,
    request: Option<u64>,
    review: Option<Box<language::Review>>,
    source: String,
    message: String,
    detail: String,
    severity: Severity,
    actions: Vec<String>,
    dialog: bool,
    close: Option<usize>,
    progress: Option<Progress>,
    toast: Option<Instant>,
    unread: bool,
    expanded: bool,
}
impl Notice {
    fn new(message: String) -> Self {
        Self {
            key: 0,
            owner: String::new(),
            request: None,
            review: None,
            source: String::new(),
            message,
            detail: String::new(),
            severity: Severity::Info,
            actions: vec![],
            dialog: false,
            close: None,
            progress: None,
            toast: Some(Instant::now()),
            unread: true,
            expanded: false,
        }
    }
    fn from_event(owner: &str, source: String, event: &Value) -> Self {
        let mut item = Self::new(event["message"].as_str().unwrap_or_default().to_owned());
        item.owner = owner.to_string();
        item.source = source;
        item.request = event["id"].as_u64();
        if event["type"] == "progressStart" {
            item.message = event["title"].as_str().unwrap_or_default().to_owned();
            item.progress = Some(Progress {
                title: item.message.clone(),
                cancellable: event["cancellable"] == true,
                window: event["location"] == 10 || event["location"] == 1,
                ..Default::default()
            });
            item.unread = false;
        } else {
            item.severity = match event["level"].as_str() {
                Some("warning") => Severity::Warning,
                Some("error") => Severity::Error,
                _ => Severity::Info,
            };
            item.actions = event["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
            item.dialog = event["modal"] == true;
            item.close = event["close"]
                .as_u64()
                .and_then(|n| n.try_into().ok())
                .filter(|&i| i < item.actions.len());
            item.detail = event["detail"].as_str().unwrap_or_default().to_owned();
        }
        item
    }

    fn update_progress(&mut self, event: &Value) {
        let Some(progress) = self.progress.as_mut() else {
            return;
        };
        if let Some(message) = event["message"].as_str() {
            self.message = if message.is_empty() {
                progress.title.clone()
            } else if progress.title.is_empty() {
                message.to_owned()
            } else {
                format!("{}: {message}", progress.title)
            };
        }
        if let Some(n) = event["increment"].as_f64() {
            progress.fraction =
                Some((progress.fraction.unwrap_or(0.) + (n / 100.) as f32).clamp(0., 1.));
        }
    }
    fn window(&self) -> bool {
        self.progress.as_ref().is_some_and(|v| v.window)
    }
    fn lifetime(&self) -> Duration {
        Duration::from_secs(if self.progress.is_some() {
            60
        } else if !self.actions.is_empty() || self.severity == Severity::Error {
            20
        } else {
            8
        })
    }
}

#[derive(Default)]
pub(super) struct Center {
    messages: Vec<Notice>,
    next: u64,
    pub quiet: bool,
    pub muted: HashSet<String>,
    scroll: f32,
    menu: Option<(u64, Pos2)>,
    focus: usize,
    dialog_key: u64,
    dialog_scroll: f32,
    restore_editor: bool,
}
impl Center {
    pub(super) fn unread(&self) -> usize {
        self.messages
            .iter()
            .filter(|m| m.unread && !m.dialog)
            .count()
    }
    pub(super) fn bell(&self) -> char {
        match (self.quiet, self.unread() > 0) {
            (true, true) => '\u{ec09}',
            (true, false) => icons::BELL_SLASH,
            (false, true) => '\u{eb9a}',
            _ => icons::BELL,
        }
    }
    pub(super) fn modal(&self) -> bool {
        self.menu.is_some() || self.messages.iter().any(|m| m.dialog)
    }
    pub(super) fn animating(&self) -> bool {
        self.messages
            .iter()
            .any(|m| m.toast.is_some() || m.progress.is_some())
    }
    pub(super) fn window_status(&self) -> Option<&str> {
        self.messages
            .iter()
            .rev()
            .find(|item| item.window() && !item.message.is_empty())
            .map(|n| n.message.as_str())
    }
    pub(super) fn dismiss_reviews(&mut self) {
        self.messages.retain(|m| m.review.is_none());
    }
    pub(super) fn remove_owner(&mut self, owner: &str) {
        self.messages.retain(|m| m.owner != owner);
        if self
            .menu
            .is_some_and(|(key, _)| !self.messages.iter().any(|m| m.key == key))
        {
            self.menu = None;
        }
    }
    fn push(&mut self, mut item: Notice) -> Option<Notice> {
        self.next += 1;
        item.key = self.next;
        if item.dialog
            || item.window()
            || (item.severity != Severity::Error
                && (self.quiet || self.muted.contains(&item.owner)))
        {
            item.toast = None;
        }
        if item.owner.is_empty()
            && let Some(last) = self.messages.last_mut()
            && last.owner.is_empty()
            && last.message == item.message
        {
            *last = item;
            return None;
        }
        self.messages.push(item);
        if self.messages.len() > 100
            && let Some(i) = self
                .messages
                .iter()
                .position(|n| n.progress.is_none() && !n.dialog)
        {
            return Some(self.messages.remove(i));
        }
        None
    }
    fn progress(&mut self, owner: &str, event: &Value) {
        let Some(i) = self.messages.iter().position(|m| {
            m.owner == owner && m.request == event["id"].as_u64() && m.progress.is_some()
        }) else {
            return;
        };
        if event["type"] == "progressEnd" {
            self.messages.remove(i);
        } else {
            self.messages[i].update_progress(event);
        }
    }
    fn status(&mut self, open: bool) {
        for m in &mut self.messages {
            if open {
                m.unread = false;
                m.toast = None;
            } else if m.toast.is_some_and(|t| t.elapsed() > m.lifetime()) {
                m.toast = None;
            }
        }
    }
    fn silence(&mut self) {
        self.quiet = !self.quiet;
        if self.quiet {
            for m in &mut self.messages {
                if m.severity != Severity::Error {
                    m.toast = None;
                }
            }
        }
    }
}

impl VSCodeClone {
    pub(super) fn request_edit_review(
        &mut self,
        owner: String,
        detail: String,
        review: language::Review,
    ) {
        let title = if let Some(language) = owner.strip_prefix("lsp:") {
            format!("{language} language server")
        } else {
            self.extension_host
                .catalog
                .iter()
                .find(|e| e.id == owner)
                .map_or(owner.as_str(), |e| e.title())
                .to_string()
        };
        let mut item = Notice::new(format!("Apply workspace changes from {title}?"));
        item.owner = owner;
        item.detail = detail;
        item.actions = vec!["Apply".into(), "Cancel".into()];
        item.close = Some(1);
        item.dialog = true;
        item.severity = Severity::Warning;
        item.review = Some(Box::new(review));
        if !self.notices.modal() {
            self.notices.restore_editor = self.editor_focused || self.editor_focus_request;
        }
        self.editor_focused = false;
        self.editor_focus_request = false;
        self.push_notification(item);
    }

    fn notification_reply(&mut self, item: Notice, choice: Option<usize>) {
        if let Some(review) = item.review {
            self.finish_workspace_review(*review, choice == Some(0));
            return;
        }
        if let Some(id) = item.request {
            self.extension_host.send_to(
                &item.owner,
                &json!({"type":"uiResult","id":id,"value":choice}),
            );
        }
    }

    fn push_notification(&mut self, item: Notice) {
        if let Some(expired) = self.notices.push(item) {
            self.notification_reply(expired, None);
        }
    }
    pub(super) fn notify(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.output_log.push(message.clone());
        self.push_notification(Notice::new(message));
    }
    pub(super) fn notification_event(&mut self, ctx: &egui::Context, owner: &str, event: &Value) {
        if event["type"] == "progressReport" || event["type"] == "progressEnd" {
            self.notices.progress(owner, event);
        } else {
            let title = self
                .extension_host
                .catalog
                .iter()
                .find(|e| e.id == owner)
                .map_or(owner, |e| e.title())
                .to_owned();
            let item = Notice::from_event(owner, title, event);
            if item.dialog {
                if !self.notices.modal() {
                    self.notices.restore_editor = self.editor_focused || self.editor_focus_request;
                }
                self.editor_focused = false;
                self.editor_focus_request = false;
                ctx.memory_mut(|m| m.stop_text_input());
            }
            self.push_notification(item);
        }
        ctx.request_repaint();
    }

    pub(super) fn notification_action(&mut self, action: &str) {
        match action {
            "notice-show" => {
                self.notification_center_open = true;
                self.notices.scroll = 0.;
            }
            "notice-hide" => self.notification_center_open = false,
            "notice-toggle" => self.notification_center_open = !self.notification_center_open,
            "notice-accept" => {
                if let Some(i) = self.notices.messages.iter().rposition(|m| {
                    !m.dialog
                        && !m.actions.is_empty()
                        && (self.notification_center_open || m.toast.is_some())
                }) {
                    let notice = self.notices.messages.remove(i);
                    self.notification_reply(notice, Some(0));
                }
            }
            "notice-hide-toasts" => {
                for n in &mut self.notices.messages {
                    n.toast = None;
                }
            }
            "notice-dnd" => self.notices.silence(),
            "notice-clear" => {
                let mut kept = Vec::new();
                for n in std::mem::take(&mut self.notices.messages) {
                    if n.progress.is_some() || n.dialog {
                        kept.push(n);
                    } else {
                        self.notification_reply(n, None);
                    }
                }
                self.notices.messages = kept;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_is_isolated_per_extension_and_completion_removes_only_its_own_entry() {
        let mut c = Center::default();
        for name in ["one", "two"] {
            c.push(Notice::from_event(
                name,
                name.into(),
                &json!({"type":"progressStart","id":1,"title":"Compiling"}),
            ));
        }
        c.progress(
            "two",
            &json!({"type":"progressReport","id":1,"message":"tests","increment":25}),
        );
        c.progress(
            "two",
            &json!({"type":"progressReport","id":1,"increment":36}),
        );
        assert_eq!(c.messages[1].message, "Compiling: tests");
        assert_eq!(
            c.messages[1].progress.as_ref().unwrap().fraction,
            Some(0.61)
        );
        assert!(c.messages[0].progress.as_ref().unwrap().fraction.is_none());
        c.progress("one", &json!({"type":"progressEnd","id":1}));
        assert_eq!(c.messages.len(), 1);
        assert_eq!(c.messages[0].owner, "two");
    }
    #[test]
    fn quiet_mode_and_toast_timeout_retain_actions_until_dismissed() {
        let mut c = Center::default();
        c.silence();
        for level in ["info", "warning", "error"] {
            c.push(Notice::from_event(
                "one",
                "Example".into(),
                &json!({"type":"message","id":1,"items":["Keep"],"level":level}),
            ));
        }
        assert_eq!(c.messages.iter().filter(|n| n.toast.is_some()).count(), 1);
        assert_eq!(c.unread(), 3);
        c.messages[2].toast = Some(Instant::now() - Duration::from_secs(60));
        c.status(false);
        assert!(c.messages[2].toast.is_none());
        c.status(true);
        assert_eq!(c.unread(), 0);
        assert_eq!(c.messages[2].actions[0], "Keep");
    }
}
