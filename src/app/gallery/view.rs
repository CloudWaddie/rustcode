use super::*;
use controls::{focus_border, label, text_width, tool_button};
const ROW: f32 = 72.;
const SECTION: f32 = 29.;

pub(super) fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(w.max(0.), h.max(0.)))
}

fn consume(ctx: &egui::Context, key: Key) {
    ctx.input_mut(|i| {
        i.events
            .retain(|e| !matches!(e,egui::Event::Key{key:k,..} if *k==key))
    });
}

impl VSCodeClone {
    fn select_suggestion(&mut self, ctx: &egui::Context, index: usize) {
        let Some(suggestion) = self.gallery.suggestions.get(index) else {
            return;
        };
        let at = self.extensions_query.rfind(' ').map_or(0, |i| i + 1);
        self.extensions_query.truncate(at);
        self.extensions_query.push_str(suggestion);
        if !suggestion.ends_with(':') {
            self.extensions_query.push(' ')
        }
        let id = field_id();
        let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(self.extensions_query.chars().count()),
            )));
        state.store(ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
        self.gallery.suggestions.clear();
        self.gallery.submit(ctx, &self.extensions_query, true);
        ctx.request_repaint();
    }
    pub(in crate::app) fn extensions_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.activity != Activity::Extensions || !self.sidebar_visible {
            return false;
        }
        let (typing, list) = ctx.memory(|m| (m.has_focus(field_id()), m.has_focus(list_id())));
        if !typing && !list {
            return false;
        }
        let mods = controls::key_modifiers(ctx);
        let pressed = |key| ctx.input(|i| i.key_pressed(key));
        if mods.command && mods.shift && pressed(Key::X) {
            self.focus_extensions();
            return true;
        }
        if mods.command
            && (pressed(Key::P)
                || pressed(Key::S)
                || pressed(Key::W)
                || pressed(Key::B)
                || pressed(Key::N)
                || pressed(Key::Comma)
                || mods.shift && !pressed(Key::ArrowLeft) && !pressed(Key::ArrowRight))
        {
            return false;
        }
        if typing && !self.gallery.suggestions.is_empty() {
            let n = self.gallery.suggestions.len();
            if pressed(Key::ArrowDown) || pressed(Key::ArrowUp) {
                let down = pressed(Key::ArrowDown);
                self.gallery.suggested =
                    (self.gallery.suggested + if down { 1 } else { n - 1 }) % n;
                consume(ctx, if down { Key::ArrowDown } else { Key::ArrowUp });
                return true;
            }
            if pressed(Key::Tab) || pressed(Key::Enter) {
                consume(ctx, Key::Tab);
                consume(ctx, Key::Enter);
                self.select_suggestion(ctx, self.gallery.suggested);
                return true;
            }
            if pressed(Key::Escape) {
                self.gallery.suggestions.clear();
                consume(ctx, Key::Escape);
                return true;
            }
        }
        if pressed(Key::Escape) {
            consume(ctx, Key::Escape);
            if list {
                self.gallery.focus = true;
            } else {
                ctx.memory_mut(|m| m.surrender_focus(field_id()));
                self.editor_focus_request = true;
            }
            return true;
        }
        if list && (pressed(Key::Tab) || mods.command && pressed(Key::F)) {
            consume(ctx, Key::Tab);
            self.gallery.focus = true;
            return true;
        }
        if typing && mods.command && pressed(Key::F) {
            self.gallery.focus = true;
            return true;
        }
        let index = self
            .gallery
            .rows
            .iter()
            .position(|r| Some(&r.id) == self.gallery.selected.as_ref());
        let count = self.gallery.rows.len();
        if count > 0
            && (pressed(Key::ArrowDown)
                || pressed(Key::ArrowUp)
                || typing && pressed(Key::Tab)
                || list
                    && (pressed(Key::Home)
                        || pressed(Key::End)
                        || pressed(Key::PageDown)
                        || pressed(Key::PageUp)))
        {
            let index = if typing {
                0
            } else if pressed(Key::Home) {
                0
            } else if pressed(Key::End) {
                count - 1
            } else if pressed(Key::ArrowDown) || pressed(Key::PageDown) {
                (index.unwrap_or(0) + if pressed(Key::PageDown) { 8 } else { 1 }).min(count - 1)
            } else {
                index
                    .unwrap_or(0)
                    .saturating_sub(if pressed(Key::PageUp) { 8 } else { 1 })
            };
            let card = self.gallery.rows[index].clone();
            self.gallery.selected = Some(card.id.clone());
            self.gallery.reveal = true;
            ctx.memory_mut(|m| m.request_focus(list_id()));
            for k in [
                Key::ArrowDown,
                Key::ArrowUp,
                Key::Tab,
                Key::Home,
                Key::End,
                Key::PageDown,
                Key::PageUp,
            ] {
                consume(ctx, k)
            }
            return true;
        }
        if pressed(Key::Enter) {
            consume(ctx, Key::Enter);
            if let Some(card) = self.gallery.rows.get(index.unwrap_or(0)).cloned() {
                self.open_extension(ctx, card, true);
                ctx.memory_mut(|m| {
                    m.surrender_focus(field_id());
                    m.surrender_focus(list_id());
                });
            } else if let Some((_, batch)) = self.gallery.next.take() {
                self.gallery.fetch(ctx, batch)
            }
            return true;
        }
        if list
            && mods.command
            && pressed(Key::C)
            && let Some(id) = &self.gallery.selected
        {
            ctx.copy_text(id.clone());
            return true;
        }
        typing || list && !mods.command
    }

    fn extension_lists(&self) -> Vec<(&'static str, Vec<Card>)> {
        let g = &self.gallery;
        let q = &g.query;
        let mut local: Vec<_> = g
            .local
            .iter()
            .filter(|item| q.includes(item))
            .cloned()
            .collect();
        if q.empty {
            return if g.local.is_empty() {
                vec![("Installed", local), ("Popular", g.remote.clone())]
            } else {
                vec![("Installed", local)]
            };
        }
        let disabled = |entry: &Card| !self.extension_enabled(&entry.id);
        let items = match q.scope.as_str() {
            "@builtin" => {
                return ["Features", "Themes", "Programming Languages"]
                    .into_iter()
                    .filter_map(|name| {
                        let cards: Vec<_> = g
                            .builtin
                            .iter()
                            .filter(|c| {
                                matches!(c.source,Source::Builtin(group,_) if group==name)
                                    && q.includes(c)
                            })
                            .cloned()
                            .collect();
                        (!cards.is_empty()).then_some((name, cards))
                    })
                    .collect();
            }
            "@enabled" => local.into_iter().filter(|c| !disabled(c)).collect(),
            "@disabled" => local.into_iter().filter(disabled).collect(),
            "@running" => local
                .into_iter()
                .filter(|c| self.extension_host.is_running(&c.id))
                .collect(),
            "@workspaceunsupported" => local
                .into_iter()
                .filter(|c| {
                    c.local_manifest().is_some_and(|m| {
                        m["capabilities"]["untrustedWorkspaces"]["supported"] != true
                    })
                })
                .collect(),
            "@updates" | "@outdated" => local
                .into_iter()
                .filter(|c| g.updates.contains_key(&c.id))
                .collect(),
            "@installed" => local,
            "@recommended" | "@workspace" => local
                .into_iter()
                .filter(|c| g.recommended.contains(&c.id))
                .chain(g.remote.iter().filter(|c| c.matches(&q.text)).cloned())
                .collect(),
            _ if !q.ids.is_empty() => local
                .into_iter()
                .chain(g.builtin.iter().filter(|c| q.includes(c)).cloned())
                .chain(g.remote.iter().cloned())
                .collect(),
            _ => {
                if q.scope == "@popular"
                    || q.scope == "@recentlypublished"
                    || q.text.is_empty() && q.ext.is_empty() && q.category.is_empty()
                {
                    local.clear()
                }
                let ids: HashSet<_> = local.iter().map(|item| item.id.clone()).collect();
                local.extend(g.remote.iter().filter(|r| !ids.contains(&r.id)).cloned());
                local
            }
        };
        let mut items = items;
        if q.sort == "name" {
            items.sort_by_cached_key(|i| i.title.to_lowercase())
        }
        vec![("", items)]
    }
    pub(in crate::app) fn draw_extensions_sidebar(&mut self, ui: &mut Ui, area: Rect) {
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        let (x, y, w) = (area.left(), area.top(), area.width());
        if w < 85. || area.height() < 65. {
            return;
        }
        label(
            &p,
            rect(x + 13., y, w - 69., 34.),
            self.gallery.query.title(),
            bold(12.),
            FG(),
        );
        let right = area.right();
        if tool_button(
            ui,
            Pos2::new(right - 42., y + 17.),
            icons::REFRESH,
            "Refresh Extensions",
            false,
            true,
        ) {
            self.refresh_extensions(ui.ctx(), true)
        }
        if tool_button(
            ui,
            Pos2::new(right - 16., y + 17.),
            icons::ELLIPSIS,
            "Views and More Actions",
            false,
            true,
        ) {
            self.extension_menu(ui.ctx(), Pos2::new(right - 27., y + 28.), Menu::More)
        }
        let input = rect(x + 9., y + 37., w - 18., 26.);
        let focus = std::mem::take(&mut self.gallery.focus);
        let changed = controls::search_field(
            ui,
            input,
            &mut self.extensions_query,
            field_id(),
            "Search Extensions in Marketplace",
            48.,
            focus,
            "",
        );
        if changed {
            self.gallery.suggestions = Query::suggestions(&self.extensions_query);
            self.gallery.suggested = 0;
            self.gallery.submit(ui.ctx(), &self.extensions_query, false);
        }
        let end = input.right_center();
        if tool_button(
            ui,
            end - Vec2::X * 34.,
            icons::CLEAR_ALL,
            "Clear Extensions Search Results",
            false,
            !self.extensions_query.is_empty(),
        ) {
            self.extension_query(ui.ctx(), "")
        }
        if tool_button(
            ui,
            end - Vec2::X * 11.,
            icons::FILTER,
            "Filter Extensions...",
            false,
            true,
        ) {
            self.extension_menu(
                ui.ctx(),
                input.right_bottom() - Vec2::new(22., 2.),
                Menu::Filter,
            )
        }
        self.gallery.input = Some(input);
        if !ui.memory(|m| m.has_focus(field_id())) {
            self.gallery.suggestions.clear();
        }
        let offset = if self.gallery.query.empty { 73. } else { 74. };
        let port = rect(x + 5., y + offset, w - 10., area.height() - offset - 1.);
        if !port.is_positive() {
            return;
        }
        if self.gallery.search.is_some() || self.gallery.next.is_some() {
            let progress = ui.input(|i| (i.time % 1.4) as f32 / 1.4);
            let track = rect(x, y + 32., w, 2.);
            p.with_clip_rect(track).rect_filled(
                rect(x - w * 0.25 + progress * w * 1.25, y + 32., w * 0.25, 2.),
                0,
                ACCENT(),
            );
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
        let sections = self.extension_lists();
        self.gallery.rows = sections
            .iter()
            .filter(|(name, _)| !self.gallery.hidden.contains(*name))
            .flat_map(|(_, entries)| entries.iter().cloned())
            .collect();
        let mut height = sections
            .iter()
            .map(|(name, items)| {
                (if name.is_empty() { 0. } else { SECTION })
                    + if self.gallery.hidden.contains(*name) {
                        0.
                    } else {
                        items.len() as f32 * ROW
                    }
            })
            .sum::<f32>();
        let empty = self.gallery.rows.is_empty()
            && self.gallery.hidden.is_empty()
            && self.gallery.search.is_none()
            && self.gallery.next.is_none();
        if empty || self.gallery.message.is_some() {
            height += 60.
        }
        if ui.rect_contains_pointer(port) {
            self.gallery.offset -= ui.input(|i| i.smooth_scroll_delta.y) * 1.5;
        }
        if std::mem::take(&mut self.gallery.reveal) {
            let mut start = 0.;
            for (name, items) in &sections {
                if !name.is_empty() {
                    start += SECTION
                }
                if self.gallery.hidden.contains(*name) {
                    continue;
                }
                if let Some(i) = items
                    .iter()
                    .position(|r| self.gallery.selected.as_ref() == Some(&r.id))
                {
                    let top = start + i as f32 * ROW;
                    self.gallery.offset =
                        self.gallery.offset.min(top).max(top + ROW - port.height());
                    break;
                }
                start += items.len() as f32 * ROW;
            }
        }
        self.gallery.offset = self
            .gallery
            .offset
            .clamp(0., (height - port.height()).max(0.));
        let mut top = port.top() - self.gallery.offset;
        let p = p.with_clip_rect(p.clip_rect().intersect(port));
        ui.interact(port, list_id(), Sense::focusable_noninteractive());
        self.gallery.icons.poll(ui.ctx());
        for (i, (name, items)) in sections.into_iter().enumerate() {
            if !name.is_empty() {
                let header = rect(port.left(), top, port.width(), SECTION);
                top += SECTION;
                if header.intersects(port) {
                    if i != 0 {
                        p.rect_filled(header.with_max_y(header.top() + 1.), 0, BORDER());
                    }
                    let collapsed = self.gallery.hidden.contains(name);
                    let resp =
                        ui.interact(header.intersect(port), list_id().with(name), Sense::click());
                    if resp.hovered() {
                        p.rect_filled(header, 4, HOVER());
                    }
                    p.text(
                        header.left_center() + Vec2::X * 14.,
                        Align2::CENTER_CENTER,
                        if collapsed {
                            icons::CHEVRON_RIGHT
                        } else {
                            icons::CHEVRON_DOWN
                        }
                        .to_string(),
                        font(14.),
                        FG_DIM(),
                    );
                    label(
                        &p,
                        header.shrink2(Vec2::new(24., 0.)),
                        name,
                        bold(12.),
                        FG(),
                    );
                    if name != "Popular" {
                        let n = items.len().to_string();
                        let r = Rect::from_center_size(
                            header.right_center() - Vec2::X * 16.,
                            Vec2::new((text_width(&p, &n, font(11.)) + 10.).max(18.), 18.),
                        );
                        p.rect_filled(r, 9, BADGE());
                        p.text(
                            r.center(),
                            Align2::CENTER_CENTER,
                            n,
                            font(11.),
                            Color32::WHITE,
                        );
                    }
                    if resp.clicked() {
                        if collapsed {
                            self.gallery.hidden.remove(name);
                        } else {
                            self.gallery.hidden.insert(name.into());
                        }
                    }
                }
            }
            if self.gallery.hidden.contains(name) {
                continue;
            }
            for item in items {
                let row = rect(port.left(), top, port.width(), ROW);
                top += ROW;
                if row.intersects(port) {
                    self.extension_row(ui, &p, row, item)
                }
            }
        }
        if let Some(err) = &self.gallery.message {
            let pos = Pos2::new(port.left() + 24., top + 12.);
            p.text(
                pos,
                Align2::CENTER_CENTER,
                icons::ERROR.to_string(),
                font(14.),
                ERROR(),
            );
            let galley = p.layout(
                format!("Error while fetching extensions. {err}"),
                font(13.),
                FG(),
                (port.width() - 42.).max(30.),
            );
            p.galley(pos + Vec2::new(13., -8.), galley, FG());
        } else if empty {
            let msg = if self.gallery.query.scope == "@installed" {
                "No extensions installed."
            } else if self.gallery.query.scope == "@updates" {
                "All your extensions are up to date."
            } else {
                "No extensions found."
            };
            label(
                &p,
                rect(x + 16., top, w - 30., 28.),
                msg,
                font(13.),
                FG_DIM(),
            );
        }
        if height - self.gallery.offset < port.height() + ROW * 3. {
            self.gallery.start_more(ui.ctx())
        }
        controls::scrollbar(
            ui,
            list_id().with("scroll"),
            port,
            height,
            &mut self.gallery.offset,
        );
    }
    fn extension_row(&mut self, ui: &mut Ui, p: &egui::Painter, row: Rect, card: Card) {
        let id = list_id().with(&card.id);
        let hit = row.intersect(p.clip_rect());
        if !hit.is_positive() {
            return;
        }
        let response = ui.interact(hit, id, Sense::click());
        let selected = self.gallery.selected.as_ref() == Some(&card.id);
        let hovered = response.hovered();
        let focused = ui.memory(|m| m.has_focus(list_id()) || m.has_focus(id));
        if selected {
            p.rect_filled(
                row,
                4,
                if focused {
                    mix(BG(), FG(), 0.16)
                } else {
                    ACTIVE()
                },
            );
            if focused {
                p.rect_stroke(row, 4, Stroke::new(1., focus_border()), StrokeKind::Inside);
            }
        } else if hovered {
            p.rect_filled(row, 4, HOVER());
        }
        let installed = card.builtin() || self.gallery.installed(&card.id).is_some();
        let disabled = installed && !self.extension_enabled(&card.id);
        let dim = disabled && !hovered && !selected;
        let bright = if dim {
            FG_DIM()
        } else if hovered || selected {
            FG_BRIGHT()
        } else {
            FG()
        };
        let foreground = if dim {
            FG_DISABLED()
        } else if selected || hovered {
            FG()
        } else {
            FG_DIM()
        };
        let (x, y) = (row.left() + 68., row.top());
        let right = row.right() - 8.;
        self.gallery
            .icons
            .paint(p, rect(row.left() + 16., y + 18., 36., 36.), &card, dim);
        let mut title_end = right;
        if card.downloads > 0 && row.width() >= 212. {
            let shown = model::downloads(card.downloads);
            let average = if card.rating > 0. && row.width() > 254. {
                format!("  {} {:.1}", icons::STAR_FULL, card.rating)
            } else {
                String::new()
            };
            let desc = format!("\u{ea9a} {shown}{average}");
            let width = text_width(p, &desc, font(11.));
            title_end -= width + 6.;
            label(
                p,
                rect(title_end + 6., y + 5., width + 1., 20.),
                &desc,
                font(11.),
                foreground,
            );
        }
        label(
            p,
            rect(x, y + 4., title_end - x, 20.),
            &card.title,
            bold(13.),
            bright,
        );
        label(
            p,
            rect(x, y + 23., right - x, 20.),
            &card.description,
            font(13.),
            foreground,
        );
        let busy = self.gallery.busy(&card.id);
        let updated = self.gallery.updates.contains_key(&card.id);
        let gear = installed && !busy;
        let btn = if busy {
            "Working…"
        } else if updated {
            "Update"
        } else if installed {
            ""
        } else {
            "Install"
        };
        let mut end = right - if gear { 23. } else { 0. };
        let mut used = false;
        let center = Pos2::new(right - 9., y + 55.);
        if gear && hit.contains(center) {
            let resp = ui
                .interact(
                    Rect::from_center_size(center, Vec2::splat(20.)).intersect(hit),
                    id.with("manage"),
                    Sense::click(),
                )
                .on_hover_text("Manage");
            if resp.hovered() {
                p.rect_filled(resp.rect, 4, ACTIVE());
            }
            p.text(
                center,
                Align2::CENTER_CENTER,
                icons::SETTINGS_GEAR.to_string(),
                font(14.),
                foreground,
            );
            if resp.clicked() {
                used = true;
                self.extension_menu(
                    ui.ctx(),
                    center + Vec2::new(-10., 9.),
                    Menu::Manage(card.clone()),
                );
            }
        }
        if !btn.is_empty() {
            let width = text_width(p, btn, font(11.)) + 14.;
            let r = rect(end - width, y + 45., width, 19.);
            end -= width + 5.;
            if hit.intersects(r) {
                let resp = ui.interact(r.intersect(hit), id.with("install"), Sense::click());
                p.rect_filled(
                    r,
                    4,
                    if busy {
                        PANEL_ALT()
                    } else if resp.hovered() {
                        BUTTON_HOVER()
                    } else {
                        BUTTON()
                    },
                );
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    btn,
                    font(11.),
                    if busy { FG_DIM() } else { Color32::WHITE },
                );
                if resp.clicked() && !busy {
                    used = true;
                    self.package_prompt(ui.ctx(), card.clone(), false);
                }
            }
        } else if disabled && row.width() >= 215. {
            let text = format!("{} Disabled", icons::CHECK);
            let width = text_width(p, &text, font(11.));
            end -= width + 5.;
            controls::styled_label(
                p,
                rect(end + 3., y + 44., width + 1., 20.),
                &text,
                font(11.),
                foreground,
                true,
            );
        }
        let pad = if card.verified {
            p.text(
                Pos2::new(x + 6., y + 54.),
                Align2::CENTER_CENTER,
                icons::VERIFIED.to_string(),
                font(13.),
                LINK(),
            );
            15.
        } else {
            0.
        };
        label(
            p,
            rect(x + pad, y + 44., end - x - pad, 20.),
            &card.publisher,
            bold(11.),
            foreground,
        );
        if response.secondary_clicked() {
            self.gallery.selected = Some(card.id.clone());
            self.extension_menu(
                ui.ctx(),
                response.interact_pointer_pos().unwrap_or(center),
                Menu::Manage(card.clone()),
            );
        } else if response.clicked() && !used {
            self.open_extension(ui.ctx(), card.clone(), response.double_clicked());
            ui.memory_mut(|m| m.request_focus(list_id()));
        }
        response.on_hover_ui(|ui| {
            ui.set_max_width(310.);
            ui.strong(format!("{}  v{}", card.title, card.version));
            ui.label(&card.description);
            ui.label(format!("{} · {}", card.id, card.source()));
        });
    }

    pub(super) fn suggestion_overlay(&mut self, ui: &mut Ui, root: Rect) {
        if self.gallery.suggestions.is_empty()
            || self.activity != Activity::Extensions
            || !self.sidebar_visible
            || !ui.memory(|m| m.has_focus(field_id()))
        {
            return;
        }
        let Some(input) = self.gallery.input else {
            return;
        };
        let n = self.gallery.suggestions.len();
        let width = root.width().min(404.);
        let x = (input.left() + text_width(ui.painter(), &self.extensions_query, font(13.)) + 8.)
            .min(root.right() - width);
        let y = input.bottom() - 1.;
        let visible = ((root.bottom() - y - 3.) / 20.).floor().clamp(1., 12.) as usize;
        let start = (self.gallery.suggested + 1).saturating_sub(visible);
        let panel = rect(x, y, width, 20. * n.min(visible) as f32 + 3.);
        controls::popup(ui.painter(), panel);
        for i in start..(start + visible).min(n) {
            let r = rect(x + 2., y + 1. + (i - start) as f32 * 20., width - 4., 20.);
            let resp = ui.interact(r, list_id().with(("hint", i)), Sense::click());
            if i == self.gallery.suggested || resp.hovered() {
                ui.painter().rect_filled(r, 4, ACTIVE());
            }
            label(
                ui.painter(),
                r.shrink2(Vec2::new(5., 0.)),
                &self.gallery.suggestions[i],
                bold(13.),
                LINK(),
            );
            if resp.clicked() {
                self.select_suggestion(ui.ctx(), i);
                break;
            }
        }
        if ui.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|pos| !panel.contains(pos) && !input.contains(pos))
        }) {
            self.gallery.suggestions.clear()
        }
    }
}
