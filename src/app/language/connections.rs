use super::*;
use std::sync::mpsc::{self, TryRecvError};
use std::time::Duration;

impl VSCodeClone {
    pub(in crate::app) fn stop_language_servers(&mut self) {
        self.notices.dismiss_reviews();
        self.lsp_startup.clear();
        self.background_servers.clear();
        self.lsp_failed_languages.clear();
        self.lsp_language = None;
        self.lsp = None;
        self.lsp_active_document = None;
        self.language_requests = Requests::default();
        self.lsp_workspace_symbols.clear();
        self.lsp_versions.clear();
        self.lsp_diagnostics.clear();
        self.extension_host.clear_lsp_diagnostics();
        self.lsp_symbols.clear();
        self.lsp_inlay_hints.clear();
        self.lsp_semantic_tokens.clear();
        self.lsp_semantic_requested.clear();
        self.lsp_folding_ranges.clear();
        self.lsp_document_highlights.clear();
        self.clear_lsp_session_state();
    }

    fn forget_document(&mut self, path: &Path) {
        self.language_requests.forget(path);
        self.lsp_versions.remove(path);
        self.lsp_diagnostics.remove(path);
        self.extension_host.lsp_diagnostics(path, &Value::Null);
        self.lsp_symbols.remove(path);
        self.lsp_inlay_hints.remove(path);
        self.lsp_semantic_tokens.remove(path);
        self.lsp_semantic_requested.remove(path);
        self.lsp_folding_ranges.remove(path);
        self.lsp_document_highlights.remove(path);
    }
    pub(in crate::app) fn stop_language_server(&mut self, language: &str) {
        self.notices.remove_owner(&format!("lsp:{language}"));
        self.language_requests.remove_server(language);
        self.lsp_workspace_symbols
            .retain(|s| path_lsp_language(&s.1) != Some(language));
        self.lsp_startup.remove(language);
        self.background_servers.remove(language);
        self.lsp_failed_languages.remove(language);
        if self.lsp_language.as_deref() == Some(language) {
            self.lsp = None;
            self.lsp_language = None;
            self.lsp_active_document = None;
            self.clear_lsp_session_state();
        }
        let stale: Vec<_> = self
            .lsp_versions
            .keys()
            .filter(|p| path_lsp_language(p) == Some(language))
            .cloned()
            .collect();
        for path in stale {
            self.forget_document(&path);
        }
        self.lsp_diagnostics
            .retain(|path, _| path_lsp_language(path) != Some(language));
    }

    pub(in crate::app) fn restart_active_server(&mut self) {
        if !self.workspace_trusted {
            self.open_trust_editor();
        } else if let Some(language) = self
            .tabs
            .get(self.active_tab)
            .and_then(|t| t.path.as_deref())
            .and_then(path_lsp_language)
        {
            self.stop_language_server(language);
            self.output_log
                .push(format!("Restarting {language} language server."));
        } else {
            self.notify("No language server is configured for this editor.");
        }
    }

    fn poll_startup(&mut self, ctx: &egui::Context) {
        let mut finished = Vec::new();
        self.lsp_startup.retain(|language, rx| {
            match rx.try_recv() {
                Ok(result) => finished.push((language.clone(), result)),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => finished.push((
                    language.clone(),
                    Err("Language server launcher exited.".to_string()),
                )),
            }
            false
        });
        if !self.lsp_startup.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
        for (language, result) in finished {
            match result {
                Ok(client) => {
                    let redraw = ctx.clone();
                    client.on_receive(move || redraw.request_repaint());
                    self.output_log
                        .push(format!("Started {language} language server."));
                    self.background_servers.insert(language, client);
                    self.picker.dirty = true;
                }
                Err(err) => {
                    if std::env::var_os("RUST_CODE_LSP_LOG").is_some() {
                        eprintln!("{language}: {err}");
                    }
                    self.output_log
                        .push(format!("Could not start {language} language server. {err}"));
                    self.lsp_failed_languages.insert(language);
                }
            }
        }
    }

    fn select_language_server(&mut self) {
        let desired = self
            .tabs
            .get(self.active_tab)
            .filter(|tab| tab.editable())
            .and_then(|tab| tab.path.as_ref())
            .filter(|p| self.scope.root(p).is_some() && path_lsp_language(p).is_some());
        let language = desired.and_then(|path| path_lsp_language(path));
        if self.lsp_active_document.as_ref() != desired {
            self.lsp_active_document = desired.cloned();
            self.clear_lsp_session_state();
        }
        if self.lsp_language.as_deref() == language {
            return;
        }
        if let (Some(client), Some(previous)) = (self.lsp.take(), self.lsp_language.take()) {
            self.background_servers.insert(previous, client);
        }
        let Some(language) = language else {
            return;
        };
        if let Some(client) = self.background_servers.remove(language) {
            self.lsp = Some(client);
            self.lsp_language = Some(language.to_owned());
        }
    }

    fn launch_visible_server(&mut self, ctx: &egui::Context, path: &Path) {
        let Some(language) = path_lsp_language(path) else {
            return;
        };
        if self.lsp_language.as_deref() == Some(language)
            || self.background_servers.contains_key(language)
            || self.lsp_failed_languages.contains(language)
            || self.lsp_startup.contains_key(language)
            || (language == "rust" && !self.extension_enabled("rust-lang.rust-analyzer"))
        {
            return;
        }
        let Some(root) = self.scope.root(path).map(Path::to_owned) else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.lsp_startup.insert(language.into(), rx);
        std::thread::spawn(move || {
            let _ = tx.send(spawn_language_server(&root, language));
        });
        ctx.request_repaint_after(Duration::from_millis(60));
    }

    pub(super) fn sync_language_servers(&mut self, ctx: &egui::Context) {
        if !self.workspace_trusted
            || crate::cli::config().disable_extensions
            || self.scope.is_empty()
        {
            return;
        }
        self.poll_startup(ctx);
        self.select_language_server();
        let mut visible = HashMap::new();
        for group in 0..self.grid.len() {
            let (tabs, active) = self.group(group);
            if let Some(tab) = tabs.get(active).filter(|tab| tab.editable())
                && let Some(path) = tab.path.as_ref().filter(|p| path_lsp_language(p).is_some())
            {
                let (start, end) = requests::visible_range(tab);
                let entry = visible.entry(path.clone()).or_insert((start, end));
                entry.0 = entry.0.min(start);
                entry.1 = entry.1.max(end);
            }
        }
        for path in visible.keys() {
            self.launch_visible_server(ctx, path);
        }
        let lenses = self.custom_setting("editor.codeLens", true);
        if self.lsp.is_none() && self.background_servers.is_empty() {
            return;
        }
        let mut documents = HashMap::new();
        // The focused view owns input. A history or index snapshot may have
        // the same path, but must never replace a live working document.
        for tab in self
            .tabs
            .get(self.active_tab)
            .into_iter()
            .chain(&self.tabs)
            .chain(self.grid.other_tabs())
            .filter(|t| t.editable())
        {
            let Some(path) = tab.path.as_deref() else {
                continue;
            };
            if self.scope.root(path).is_some()
                && let Some(language) = path_lsp_language(path)
            {
                documents.entry(path).or_insert((language, tab));
            }
        }
        let mut closed = Vec::new();
        let mut exited = Vec::new();
        for (language, client) in self
            .lsp_language
            .as_ref()
            .zip(self.lsp.as_mut())
            .into_iter()
            .chain(self.background_servers.iter_mut())
        {
            if client.exited() {
                exited.push(language.clone());
                continue;
            }
            client.set_folders(
                self.scope
                    .folders
                    .iter()
                    .map(|folder| folder.path.as_path()),
            );
            let retired: Vec<_> = client
                .tracked()
                .filter(|path| !documents.contains_key(path.as_path()))
                .cloned()
                .collect();
            for path in retired {
                client.did_close(&path);
                closed.push(path);
            }
            for (&path, &(lang, tab)) in &documents {
                if lang != language {
                    continue;
                }
                let version = client.sync(path, &tab.content, tab.disk_fingerprint);
                if self.lsp_versions.get(path) != Some(&version) {
                    self.lsp_versions.insert(path.to_owned(), version);
                    self.lsp_inlay_hints.remove(path);
                    self.lsp_document_highlights.remove(path);
                    self.lsp_folding_ranges.remove(path);
                    self.lsp_symbols.remove(path);
                    self.lsp_semantic_requested.remove(path);
                    self.lsp_semantic_tokens.remove(path);
                    if self.lsp_active_document.as_deref() == Some(path) {
                        self.lsp_code_actions.clear();
                        self.lsp_signature_last = None;
                        self.lsp_hover_last = None;
                    }
                }
                if let Some(&range) = visible.get(path) {
                    self.language_requests.observe(
                        client,
                        path,
                        language,
                        version,
                        range,
                        self.inlay_hints_enabled,
                        lenses,
                    );
                }
            }
        }
        for path in closed {
            self.forget_document(&path);
        }
        for language in exited {
            self.stop_language_server(&language);
            self.output_log.push(format!("The {language} language server exited. Run Developer: Restart Language Server to reconnect."));
            self.lsp_failed_languages.insert(language);
        }
    }
}
