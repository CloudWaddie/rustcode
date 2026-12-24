use super::view::rect;
use super::*;

#[derive(Clone)]
pub(super) enum Menu {
    Manage(Card),
    Enable(Card),
    Filter,
    More,
    Categories,
    Sort,
}

#[derive(Clone)]
pub(super) struct Prompt {
    item: Card,
    remove: bool,
    cancel: bool,
}

pub(super) enum Done {
    Installed(extensions::Local),
    Removed(String),
}

impl VSCodeClone {
    pub(super) fn extension_menu(&mut self, ctx: &egui::Context, pos: Pos2, menu: Menu) {
        self.gallery.suggestions.clear();
        self.gallery.menu = Some((pos, menu));
        self.mark_popup_open(ctx);
        ctx.request_repaint();
    }
    pub(super) fn extension_query(&mut self, ctx: &egui::Context, query: &str) {
        self.extensions_query = query.to_owned();
        self.focus_extensions();
        self.gallery.submit(ctx, query, true);
        ctx.request_repaint();
    }
    pub(super) fn package_prompt(&mut self, ctx: &egui::Context, item: Card, remove: bool) {
        let item = if !remove {
            self.gallery.updates.get(&item.id).cloned().unwrap_or(item)
        } else {
            item
        };
        self.gallery.prompt = Some(Prompt {
            item,
            remove,
            cancel: false,
        });
        self.mark_popup_open(ctx);
        ctx.request_repaint();
    }

    pub(in crate::app) fn drop_extension_contributions(&mut self, id: &str) {
        self.extension_host.stop(id);
        self.clear_extension_problems(id, None);
        self.features.remove(id);
        self.decorations.remove(id);
        self.hover.remove_provider(id,None);
        self.parameter_hints.remove_provider(id,None);
        self.drop_task_provider(id);
        self.drop_debug_provider(id);
        if self.extension_quick.as_ref().is_some_and(|q| q.owner == id) {
            self.extension_quick = None;
            self.editor_focus_request = true;
        }
        self.remove_extension_terminals(id);
        self.ghost_text = None;
        self.test_event(id, &serde_json::json!({"type":"hostExited"}));
        for entries in [
            &mut self.extension_completion_providers,
            &mut self.extension_hover_providers,
            &mut self.extension_code_action_providers,
            &mut self.extension_rename_providers,
            &mut self.extension_reference_providers,
            &mut self.extension_definition_providers,
            &mut self.extension_document_symbol_providers,
            &mut self.extension_format_providers,
        ] {
            entries.retain(|(owner, _, _)| owner != id);
        }
        self.extension_status_items
            .retain(|(owner, _), _| owner != id);
        self.extension_tree_providers
            .retain(|(owner, _)| owner != id);
        self.extension_tree_nodes
            .retain(|(owner, _, _), _| owner != id);
        self.extension_tree_children
            .retain(|(owner, _, _), _| owner != id);
        self.extension_tree_pending
            .retain(|_, (owner, _, _)| owner != id);
        self.extension_tree_collapsed_nodes
            .retain(|(owner, _, _)| owner != id);
        self.extension_tree_collapsed_views
            .retain(|(owner, _)| owner != id);
        self.notices.remove_owner(id);
    }

    pub(super) fn enable_packages(
        &mut self,
        ctx: &egui::Context,
        ids: &[String],
        workspace: bool,
        enabled: bool,
    ) {
        if workspace && self.scope.is_empty() {
            return;
        }
        if !workspace {
            let mut map = self.extension_installed.clone();
            for id in ids {
                map.insert(id.clone(), enabled);
            }
            if let Err(err) = self.update_setting(
                false,
                None,
                "extensions.installed",
                Some(serde_json::json!(map)),
            ) {
                self.notify(err);
                return;
            }
        }
        for id in ids {
            if workspace {
                self.gallery.workspace.insert(id.clone(), enabled);
            } else {
                self.gallery.workspace.remove(id);
            }
            if !enabled {
                self.drop_extension_contributions(id);
            }
        }
        self.configure_extension_host();
        self.activate_workspace_services();
        self.gallery.selected = None;
        self.save_workspace_state();
        ctx.request_repaint();
    }

    fn launch_operation(&mut self, ctx: &egui::Context, prompt: Prompt) {
        let Some(root) = extensions::directory() else {
            self.notify("No extension directory.");
            return;
        };
        let id = prompt.item.id.clone();
        if self.gallery.busy(&id) {
            return;
        }
        let version = prompt.item.version.clone();
        if prompt.remove || self.gallery.installed(&id).is_some() {
            self.drop_extension_contributions(&id);
        }
        let key = id.clone();
        let rx = task(ctx, move || {
            if prompt.remove {
                install::uninstall(&root, &id)?;
                Ok(Done::Removed(id))
            } else {
                registry::install(&root, &id, &version, false).map(Done::Installed)
            }
        });
        self.gallery.pending.push((key, rx));
    }

    pub(in crate::app) fn install_from_vsix(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Install from VSIX")
            .set_directory(&self.workspace)
            .add_filter("VS Code Extension", &["vsix"])
            .pick_file()
        else {
            return;
        };
        self.install_package_file(ctx, path);
    }
    pub(in crate::app) fn install_package_file(&mut self, ctx: &egui::Context, path: PathBuf) {
        let Some(root) = extensions::directory() else {
            self.notify("No extension directory.");
            return;
        };
        let key = path.display().to_string();
        if self.gallery.busy(&key) {
            return;
        }
        self.gallery.pending.push((
            key,
            task(ctx, move || {
                install::local(&root, &path, false).map(Done::Installed)
            }),
        ));
    }

    pub(in crate::app) fn check_extension_updates(&mut self, ctx: &egui::Context) {
        if self.gallery.checking.is_some() {
            return;
        }
        let installed: Vec<_> = self
            .extension_host
            .catalog
            .iter()
            .filter(|l| l.registry)
            .map(Entry::local)
            .collect();
        self.gallery.checking = Some(task(ctx, move || {
            let mut available = vec![];
            for item in installed {
                let candidate = Entry::remote(registry::details(&item.id, "latest")?);
                if candidate.version_key() > item.version_key() {
                    available.push(candidate)
                }
            }
            Ok(available)
        }));
    }

    fn auto_update(&mut self, item: &Entry) {
        let mut opt_in = self.gallery.auto.clone();
        if !opt_in.remove(&item.id) {
            opt_in.insert(item.id.clone());
        }
        let mut ids: Vec<_> = opt_in.iter().collect();
        ids.sort();
        if let Err(err) = self.update_setting(
            false,
            None,
            "rustCode.extensionAutoUpdate",
            Some(serde_json::json!(ids)),
        ) {
            self.notify(err)
        } else {
            self.gallery.auto = opt_in
        }
    }

    pub(super) fn poll_package_work(&mut self, ctx: &egui::Context) {
        if let Some(result) = self.gallery.checking.as_ref().and_then(receive) {
            self.gallery.checking = None;
            match result {
                Ok(updates) => {
                    self.gallery.updates = updates
                        .iter()
                        .map(|card| (card.id.clone(), card.clone()))
                        .collect();
                    let count = updates.len();
                    if count == 0 {
                        self.notify("All extensions are up to date.");
                    } else {
                        self.notify(format!(
                            "{count} extension update{} available.",
                            if count == 1 { "" } else { "s" }
                        ));
                    }
                    for item in updates
                        .into_iter()
                        .filter(|item| self.gallery.auto.contains(&item.id))
                        .collect::<Vec<_>>()
                    {
                        self.launch_operation(
                            ctx,
                            Prompt {
                                item,
                                remove: false,
                                cancel: false,
                            },
                        );
                    }
                }
                Err(err) => self.notify(err),
            }
        }
        let mut pending = std::mem::take(&mut self.gallery.pending);
        let mut reload = false;
        let mut choose_theme = None;
        for (key, rx) in pending.drain(..) {
            let Some(result) = receive(&rx) else {
                self.gallery.pending.push((key, rx));
                continue;
            };
            reload = true;
            match result {
                Ok(Done::Installed(local)) => {
                    self.drop_extension_contributions(&local.id);
                    self.gallery.updates.remove(&local.id);
                    self.notify(format!(
                        "Successfully installed {} v{}.",
                        local.title(),
                        local.version()
                    ));
                    self.gallery.selected = Some(local.id.clone());
                    if !self.gallery.auto.contains(&local.id) {
                        choose_theme = Some(local.id.clone());
                    }
                }
                Ok(Done::Removed(id)) => {
                    self.gallery.updates.remove(&id);
                    self.notify(format!("Successfully uninstalled '{id}'."));
                    self.gallery.selected = None;
                }
                Err(err) => self.notify(format!("Extension operation failed. {err}")),
            }
        }
        if reload {
            self.refresh_extensions(ctx, true);
        }
        if let Some(id) = choose_theme
            && !self.command_palette
            && !self.gallery.modal()
        {
            if theme_choices()
                .iter()
                .any(|t| t.owner.as_ref() == Some(&id))
            {
                self.show_package_themes(&id);
            } else if let Some(kind) = [file_icons::Kind::File, file_icons::Kind::Product]
                .into_iter()
                .find(|kind| {
                    self.file_icons
                        .choices(*kind)
                        .any(|t| t.owner.as_ref() == Some(&id))
                })
            {
                self.show_icon_themes(kind, Some(&id));
            }
        }
    }
    pub(super) fn manage_action(&mut self, ctx: &egui::Context, item: Card, action: &str) {
        match action {
            "enable" | "disable" | "enable-workspace" | "disable-workspace" => self
                .enable_packages(
                    ctx,
                    std::slice::from_ref(&item.id),
                    action.ends_with("-workspace"),
                    action.starts_with("enable"),
                ),
            "set-theme" => self.show_package_themes(&item.id),
            "set-file-icons" => self.show_icon_themes(file_icons::Kind::File, Some(&item.id)),
            "set-product-icons" => self.show_icon_themes(file_icons::Kind::Product, Some(&item.id)),
            "auto" => self.auto_update(&item),
            "install" | "uninstall" | "update" => {
                self.package_prompt(ctx, item, action == "uninstall")
            }
            "details" => self.open_extension(ctx, item, true),
            "ext-copy" => ctx.copy_text(format!(
                "{} v{}\n{}\n{}",
                item.title, item.version, item.description, item.id
            )),
            "ext-id" => ctx.copy_text(item.id.clone()),
            "ext-page" => ctx.open_url(egui::OpenUrl::new_tab(item.page())),
            "ext-copy-url" => ctx.copy_text(item.page()),
            "ext-publisher" => self.extension_query(ctx, &item.publisher),
            "ext-folder" => {
                if let Source::Local(local) = &item.source {
                    Self::open_folder_in_os(&local.root);
                }
            }
            _ => {}
        }
    }

    pub(in crate::app) fn extension_action(&mut self, ctx: &egui::Context, action: &str) {
        match action {
            "ext-refresh" => self.refresh_extensions(ctx, true),
            "ext-vsix" => self.install_from_vsix(ctx),
            "ext-check" => self.check_extension_updates(ctx),
            "ext-all-on" | "ext-all-off" | "ext-workspace-on" | "ext-workspace-off" => {
                let ids: Vec<_> = self
                    .extension_host
                    .catalog
                    .iter()
                    .map(|item| item.id.clone())
                    .collect();
                self.enable_packages(
                    ctx,
                    &ids,
                    action.starts_with("ext-workspace-"),
                    action.ends_with("-on"),
                )
            }
            "ext-updates" => {
                self.extension_query(ctx, "@updates");
                self.check_extension_updates(ctx);
            }
            "ext-install" | "ext-clear" => self.extension_query(ctx, ""),
            value if value.starts_with('@') => self.extension_query(ctx, value),
            _ => {}
        }
    }

    fn gallery_menu_action(&mut self, ctx: &egui::Context, menu: Menu, pos: Pos2, action: &str) {
        match menu {
            Menu::Manage(card) | Menu::Enable(card) => self.manage_action(ctx, card, action),
            Menu::Categories => self.extension_query(ctx, &format!("@category:\"{action}\" ")),
            _ => match action {
                "category" => self.extension_menu(ctx, pos, Menu::Categories),
                "sort" => self.extension_menu(ctx, pos, Menu::Sort),
                other => self.extension_action(ctx, other),
            },
        }
    }

    fn package_dialog(&mut self, ui: &mut Ui, root: Rect, mut prompt: Prompt) {
        let p = ui.painter().clone();
        let item = &prompt.item;
        let (title, caption, message) = if prompt.remove {
            (
                "Uninstall Extension",
                "Uninstall",
                format!("Are you sure you want to uninstall '{}'?", item.title),
            )
        } else {
            (
                "Do you trust this publisher?",
                "Trust Publisher & Install",
                format!(
                    "You are installing '{}' v{} from {} on Open VSX. Extensions can run code and access files on your computer. Only continue if you trust this publisher.",
                    item.title, item.version, item.publisher
                ),
            )
        };
        let width = (root.width() - 40.).clamp(220., 486.);
        let body = p.layout(message, font(13.), FG(), width - 48.);
        let bounds = Rect::from_center_size(root.center(), Vec2::new(width, 121. + body.size().y));
        ui.interact(root, list_id().with("dialog"), Sense::click());
        p.rect_filled(root, 0, Color32::from_black_alpha(136));
        controls::popup(&p, bounds);
        controls::label(
            &p,
            rect(bounds.left() + 24., bounds.top() + 14., width - 48., 26.),
            title,
            bold(16.),
            FG_BRIGHT(),
        );
        p.galley(bounds.min + Vec2::new(24., 52.), body, FG());
        let cancel = rect(bounds.right() - 106., bounds.bottom() - 45., 84., 26.);
        let w = (controls::text_width(&p, caption, font(13.)) + 26.)
            .max(80.)
            .min(width - 135.);
        let ok = rect(cancel.left() - 8. - w, cancel.top(), w, 26.);
        let yes = Self::text_button(
            ui,
            ok,
            if w < 160. && !prompt.remove {
                "Install"
            } else {
                caption
            },
            "extension-yes",
            true,
        );
        let no = Self::text_button(ui, cancel, "Cancel", "extension-no", false);
        if ui.input(|i| {
            i.key_pressed(Key::Tab)
                || i.key_pressed(Key::ArrowLeft)
                || i.key_pressed(Key::ArrowRight)
        }) {
            prompt.cancel = !prompt.cancel
        }
        p.rect_stroke(
            if prompt.cancel { cancel } else { ok }.expand(2.),
            5,
            Stroke::new(1., controls::focus_border()),
            StrokeKind::Outside,
        );
        let enter = ui.input_mut(|i| controls::take_plain_key(i, Key::Enter))
            && !self.popup_opening_this_frame(ui.ctx());
        if no || ui.input(|i| i.key_pressed(Key::Escape)) || enter && prompt.cancel {
            return;
        }
        if yes || enter {
            self.launch_operation(ui.ctx(), prompt)
        } else {
            self.gallery.prompt = Some(prompt)
        }
    }
    pub(in crate::app) fn draw_gallery_overlay(&mut self, ui: &mut Ui, root: Rect) {
        if let Some(prompt) = self.gallery.prompt.take() {
            self.package_dialog(ui, root, prompt);
            return;
        }
        let Some((pos, menu)) = self.gallery.menu.clone() else {
            self.suggestion_overlay(ui, root);
            return;
        };
        let sep = ("", "sep", "", false);
        let mut salt = "ext-menu";
        let items: Vec<_> = match &menu {
            Menu::Filter => vec![
                ("Most Popular", "@popular", "", true),
                ("Recently Published", "@recentlyPublished", "", true),
                ("Recommended", "@recommended", "", true),
                sep,
                ("Category", "category", "›", true),
                sep,
                ("Installed", "@installed", "", true),
                ("Updates", "ext-updates", "", true),
                ("Built-in", "@builtin", "", true),
                ("Enabled", "@enabled", "", true),
                ("Disabled", "@disabled", "", true),
                ("Workspace Unsupported", "@workspaceUnsupported", "", true),
                sep,
                ("Sort By", "sort", "›", true),
            ],
            Menu::Categories => query::CATEGORIES
                .iter()
                .map(|s| (*s, *s, "", true))
                .collect(),
            Menu::Sort => vec![
                ("Install Count", "@sort:installs", "", true),
                ("Rating", "@sort:rating", "", true),
                ("Name", "@sort:name", "", true),
                ("Published Date", "@sort:publishedDate", "", true),
                ("Updated Date", "@sort:updatedDate", "", true),
            ],
            Menu::More => {
                let any = !self.gallery.local.is_empty();
                vec![
                    (
                        "Check for Extension Updates",
                        "ext-check",
                        "",
                        self.gallery.checking.is_none(),
                    ),
                    ("Show Extension Updates", "ext-updates", "", true),
                    sep,
                    ("Enable All Extensions", "ext-all-on", "", any),
                    ("Disable All Installed Extensions", "ext-all-off", "", any),
                    ("Show Running Extensions", "@running", "", true),
                    ("Show Recommended Extensions", "@recommended", "", true),
                    sep,
                    ("Install from VSIX...", "ext-vsix", "", true),
                ]
            }
            Menu::Manage(card) | Menu::Enable(card) => {
                let mut list = Vec::new();
                let installed = self.gallery.installed(&card.id).is_some();
                let enabled = self.extension_enabled(&card.id);
                let allow = installed && !self.scope.is_empty();
                if installed {
                    if let Menu::Enable(_) = menu {
                        if enabled {
                            list.push(("Disable", "disable", "", true));
                            list.push(("Disable (Workspace)", "disable-workspace", "", allow));
                        } else {
                            list.push(("Enable", "enable", "", true));
                            list.push(("Enable (Workspace)", "enable-workspace", "", allow));
                        }
                    } else {
                        salt = "ext-manage";
                        if self
                            .gallery
                            .installed(&card.id)
                            .is_some_and(|c| c.has_themes())
                            && enabled
                        {
                            list.extend([("Set Color Theme", "set-theme", "", true), sep]);
                        }
                        if enabled && card.has_icons(file_icons::Kind::File) {
                            list.extend([("Set File Icon Theme", "set-file-icons", "", true), sep]);
                        }
                        if enabled && card.has_icons(file_icons::Kind::Product) {
                            list.extend([
                                ("Set Product Icon Theme", "set-product-icons", "", true),
                                sep,
                            ]);
                        }
                        list.extend([
                            ("Enable", "enable", "", !enabled),
                            (
                                "Enable (Workspace)",
                                "enable-workspace",
                                "",
                                allow && !enabled,
                            ),
                            sep,
                            ("Disable", "disable", "", enabled),
                            (
                                "Disable (Workspace)",
                                "disable-workspace",
                                "",
                                allow && enabled,
                            ),
                            sep,
                        ]);
                        if let Some(local) = self.gallery.installed(&card.id)
                            && matches!(&local.source,Source::Local(l) if l.registry)
                        {
                            list.push((
                                "Auto Update",
                                "auto",
                                if self.gallery.auto.contains(&card.id) {
                                    "✓"
                                } else {
                                    ""
                                },
                                true,
                            ));
                        }
                        if self.gallery.updates.contains_key(&card.id) {
                            list.push(("Update", "update", "", true))
                        }
                        list.push(("Uninstall", "uninstall", "", true));
                        list.push(("Open Extension Folder", "ext-folder", "", true));
                    }
                } else if !card.builtin() {
                    list.push(("Install", "install", "", true));
                }
                if !matches!(menu, Menu::Enable(_)) {
                    if !list.is_empty() {
                        list.push(sep)
                    }
                    list.extend([
                        ("Copy", "ext-copy", "", true),
                        ("Copy Extension ID", "ext-id", "", true),
                    ]);
                    if card.source() == "Open VSX" {
                        list.push(("Copy Extension Link", "ext-copy-url", "", true));
                        list.push(("Open on Open VSX", "ext-page", "", true));
                    }
                    list.push(("Open Extension Details", "details", "", true));
                }
                list
            }
        };
        if let Some(choice) = controls::context_menu(
            ui,
            root,
            pos,
            salt,
            &items,
            self.popup_opening_this_frame(ui.ctx()),
        ) {
            self.gallery.menu = None;
            if !choice.is_empty() {
                self.gallery_menu_action(ui.ctx(), menu.clone(), pos, choice)
            }
        }
    }
}
