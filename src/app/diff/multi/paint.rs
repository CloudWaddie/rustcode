use super::*;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(w.max(0.), h.max(0.)))
}
fn button(
    ui: &mut Ui,
    p: &egui::Painter,
    id: egui::Id,
    x: f32,
    y: f32,
    glyph: char,
    hint: &str,
) -> bool {
    let r = rect(x - 10., y - 10., 20., 20.).intersect(p.clip_rect());
    if !r.is_positive() {
        return false;
    }
    let resp = ui
        .interact(r, id.with(hint), Sense::click())
        .on_hover_text(hint);
    if matches!(hint, "Revert Block" | "Stage Change" | "Unstage Change") {
        p.rect_filled(r, 3, mix(EDITOR_BG(), FG(), 0.12));
    }
    if resp.hovered() {
        p.rect_filled(r, 4, HOVER());
    }
    p.text(
        Pos2::new(x, y),
        Align2::CENTER_CENTER,
        glyph.to_string(),
        font(16.),
        FG(),
    );
    resp.clicked()
}

const HEAD: f32 = 32.;
const GAP: f32 = 4.;

impl VSCodeClone {
    pub(super) fn paint_change_group(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        v: &mut Multi,
    ) -> Option<(usize, Action)> {
        let id = ui
            .scope_id()
            .with(("multi-file-review", self.tabs[self.active_tab].view_id));
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        let show_list = !v.list_hidden && r.width() >= 490.;
        let mut port = r;
        let mut action = None;
        if show_list {
            port.max.x -= (v.split_width).min(r.width() * 0.45);
            let sash = rect(port.right() - 2., r.top(), 5., r.height());
            let response = ui
                .interact(sash, id.with("divider"), Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if response.double_clicked() {
                v.split_width = 258.;
            } else if response.dragged()
                && let Some(pos) = response.interact_pointer_pos()
            {
                v.split_width = (r.right() - pos.x).clamp(144., r.width() * 0.45);
            }
            vline(
                &p,
                r,
                port.right() + 0.5,
                if response.dragged() {
                    ACCENT()
                } else {
                    BORDER()
                },
            );
        }
        let card_width = (port.width() - 16.).max(1.);
        let side = view::use_side(
            Mode::Auto,
            card_width,
            self.custom_setting("diffEditor.renderSideBySide", true),
            self.custom_setting("diffEditor.useInlineViewWhenSpaceIsLimited", true),
            self.num_setting("diffEditor.renderSideBySideInlineBreakpoint", 900.),
        );
        let mut data = v.data.borrow_mut();
        data.collect(side);
        if data.files.is_empty() {
            let msg = if !data.error.is_empty() {
                data.error.as_str()
            } else if data.pending {
                "Loading changes…"
            } else {
                "No changes to display."
            };
            label(
                &p,
                rect(r.left() + 24., r.top() + 25., r.width() - 48., 26.),
                msg,
                font(13.),
                FG_DIM(),
            );
            if data.pending {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(70));
            }
            return None;
        }
        let count = data.files.len();
        v.selected = v.selected.min(count - 1);
        let h = editor_line_height();
        let key = |k| ui.input(|input| input.key_pressed(k));
        let mods = controls::key_modifiers(ui.ctx());
        if ui.input(|input| input.pointer.any_pressed()) {
            v.focus = ui.rect_contains_pointer(r);
        }
        if !self.command_palette
            && v.focus
            && !self.terminal_focused
            && !ui.ctx().egui_wants_keyboard_input()
        {
            if key(Key::ArrowDown) || (mods.alt && key(Key::F5) && !mods.shift) {
                v.selected = (v.selected + 1) % count;
                v.reveal = true;
            } else if key(Key::ArrowUp) || (mods.alt && key(Key::F5) && mods.shift) {
                v.selected = (v.selected + count - 1) % count;
                v.reveal = true;
            } else if key(Key::Enter) {
                action = Some((v.selected, Action::Open(None)));
            } else if key(Key::Home) {
                v.selected = 0;
                v.reveal = true;
            } else if key(Key::End) {
                v.selected = count - 1;
                v.reveal = true;
            } else if key(Key::PageDown) {
                v.offset += port.height() - HEAD;
            } else if key(Key::PageUp) {
                v.offset -= port.height() - HEAD;
            } else if key(Key::Space) || key(Key::ArrowLeft) || key(Key::ArrowRight) {
                let e = &data.files[v.selected];
                let key_id = (e.group, e.path.clone());
                if key(Key::ArrowLeft) || key(Key::Space) && !v.collapsed.contains(&key_id) {
                    v.collapsed.insert(key_id);
                } else {
                    v.collapsed.remove(&key_id);
                }
            }
        }
        if show_list {
            let list = Rect::from_min_max(
                port.right_top() + Vec2::new(4., 0.),
                r.max - Vec2::new(1., 2.),
            );
            let p = p.with_clip_rect(list);
            let height = 22. * count as f32;
            if v.reveal {
                let target = v.selected as f32 * 22.;
                v.list_offset = v.list_offset.min(target).max(target + 22. - list.height());
            }
            if ui.rect_contains_pointer(list) {
                v.list_offset -= ui.input(|i| i.smooth_scroll_delta.y);
            }
            v.list_offset = v.list_offset.clamp(0., (height - list.height()).max(0.));
            let start = (v.list_offset / 22.) as usize;
            for i in start..count {
                let top = list.top() + 22. * i as f32 - v.list_offset.round();
                if top > list.bottom() {
                    break;
                }
                let bounds = rect(list.left(), top, list.width(), 22.);
                let e = &data.files[i];
                let row = ui
                    .interact(bounds.intersect(list), id.with(("file", i)), Sense::click())
                    .on_hover_text(e.path.display().to_string());
                if i == v.selected || row.hovered() {
                    p.rect_filled(
                        bounds,
                        4,
                        if v.selected == i {
                            mix(ACTIVE(), BG(), 0.17)
                        } else {
                            HOVER()
                        },
                    );
                }
                if row.clicked() {
                    v.selected = i;
                    v.reveal = true;
                    v.collapsed.remove(&(e.group, e.path.clone()));
                    if row.double_clicked() {
                        action = Some((i, Action::Open(None)));
                    }
                }
                let mut label = e.clone();
                if label.code == '?' {
                    label.code = 'A';
                }
                self.entry_label(
                    &p,
                    &v.root,
                    &label,
                    bounds.left() + 26.,
                    bounds.center().y,
                    bounds.right() - 26.,
                    bounds.right() - 14.,
                    true,
                );
            }
            scrollbar(ui, id.with("files"), list, height, &mut v.list_offset);
        }
        let mut total = 4.;
        let mut sizes = Vec::with_capacity(count);
        for (i, entry) in data.files.iter().enumerate() {
            let closed = v.collapsed.contains(&(entry.group, entry.path.clone()));
            let size = if closed {
                HEAD
            } else {
                HEAD + 4. + h * data.heights.get(&i).copied().unwrap_or(4) as f32
            };
            sizes.push((total, size, closed));
            total += size + GAP;
        }
        if std::mem::take(&mut v.reveal) {
            let (top, height, _) = sizes[v.selected];
            v.offset = v
                .offset
                .min(top - 4.)
                .max(top + height.min(port.height() - 4.) - port.height());
        }
        if ui.rect_contains_pointer(port) {
            let delta = ui.input(|i| i.smooth_scroll_delta);
            v.offset -= delta.y;
            v.horizontal = (v.horizontal - delta.x).max(0.);
        }
        v.offset = v.offset.clamp(0., (total - port.height()).max(0.));
        let paper = p.with_clip_rect(port.intersect(p.clip_rect()));
        let mut keep = HashSet::new();
        for (i, &(start, height, closed)) in sizes.iter().enumerate() {
            let y = port.top() + start - v.offset.round();
            if y + height < port.top() - 500. {
                continue;
            }
            if y > port.bottom() + 500. {
                break;
            }
            let entry = data.files[i].clone();
            keep.insert(i);
            if !closed
                && !data.values.contains_key(&i)
                && data.sent.len() < 24
                && data.sent.insert(i)
            {
                let buffer = if !entry.index() {
                    self.tabs
                        .iter()
                        .chain(self.grid.other_tabs())
                        .find(|t| t.path.as_ref() == Some(&entry.path) && t.editable() && t.dirty())
                        .map(|t| t.content.clone())
                } else {
                    None
                };
                if data.send.send((i, entry.clone(), buffer)).is_err() {
                    data.sent.remove(&i);
                    data.values
                        .insert(i, Err("Could not load this comparison.".into()));
                }
            }
            let card = rect(port.left() + 8., y, card_width, height);
            if !card.intersects(port) {
                continue;
            }
            let cp = paper.with_clip_rect(card.intersect(paper.clip_rect()));
            let head = rect(
                card.left(),
                y.max(port.top()).min(card.bottom() - HEAD),
                card.width(),
                HEAD,
            );
            let hovered = ui.rect_contains_pointer(card.intersect(port));
            let selected = i == v.selected;
            let cid = id.with(("review-card", i));
            let changeable = v.kind.mutable() && entry.group != Group::Conflict;
            if ui.input(|i| i.pointer.primary_pressed()) && hovered {
                v.selected = i;
            }
            if !closed {
                let body = Rect::from_min_max(
                    card.min + Vec2::new(0., HEAD),
                    card.max - Vec2::new(0., 3.),
                );
                let cp = cp.with_clip_rect(
                    cp.clip_rect()
                        .intersect(Rect::from_min_max(head.left_bottom(), card.max)),
                );
                if body.intersects(port) && body.is_positive() {
                    match data.values.get_mut(&i) {
                        Some(Ok(value)) => {
                            let extension = entry
                                .path
                                .extension()
                                .and_then(|v| v.to_str())
                                .unwrap_or_default();
                            let code = Code {
                                body,
                                entry: &entry,
                                changeable,
                                x_scroll: v.horizontal,
                                extension,
                                colorize: self
                                    .custom_setting("editor.bracketPairColorization.enabled", true),
                            };
                            if let Some(a) = code.draw(ui, &cp, cid, value) {
                                action = Some((i, a));
                            }
                        }
                        result => {
                            let info = if let Some(Err(error)) = result {
                                error.as_str()
                            } else {
                                "Loading…"
                            };
                            label(
                                &cp,
                                body.shrink2(Vec2::new(22., 0.)),
                                info,
                                font(13.),
                                FG_DIM(),
                            );
                        }
                    }
                }
            }
            let shade = if selected {
                mix(BG(), FG(), 0.17)
            } else if hovered {
                HOVER()
            } else {
                BG()
            };
            cp.rect_filled(
                head,
                CornerRadius {
                    nw: 6,
                    ne: 6,
                    sw: if closed { 6 } else { 0 },
                    se: if closed { 6 } else { 0 },
                },
                shade,
            );
            let icons = if selected || hovered {
                if changeable { 2 } else { 1 }
            } else {
                0
            };
            let mid = head.center().y;
            let x = head.left();
            let right = head.right() - 10. - icons as f32 * 26.;
            let fold = ui.interact(
                rect(x, head.top(), right - x, HEAD).intersect(port),
                cid.with("header"),
                Sense::click(),
            );
            cp.text(
                Pos2::new(x + 19., mid),
                Align2::CENTER_CENTER,
                if closed {
                    icons::CHEVRON_RIGHT
                } else {
                    icons::CHEVRON_DOWN
                }
                .to_string(),
                font(14.),
                FG_DIM(),
            );
            let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
            let dir = entry
                .path
                .strip_prefix(&v.root)
                .unwrap_or(&entry.path)
                .parent()
                .unwrap_or_else(|| Path::new(""))
                .to_string_lossy();
            let (icon, color) = self.workbench_file_icon(&name);
            cp.text(
                Pos2::new(x + 47., mid),
                Align2::CENTER_CENTER,
                icon.to_string(),
                seti_font(18.),
                color,
            );
            label(
                &cp,
                rect(x + 59., mid - 12., right - x - 59., 22.),
                &name,
                font(13.),
                FG(),
            );
            let mut cursor = x + 59. + text_width(&cp, &name, font(13.)) + 6.;
            if !dir.is_empty() {
                label(
                    &cp,
                    rect(cursor, mid - 11., right - cursor, 22.),
                    &dir,
                    font(12.),
                    FG_DIM(),
                );
                cursor += text_width(&cp, &dir, font(12.)) + 6.;
            }
            if !matches!(entry.code, 'M' | 'T') && cursor + 22. < right {
                let badge = if entry.code == '?' {
                    'A'
                } else {
                    entry.badge()
                };
                cp.text(
                    Pos2::new(cursor + 11., mid - 1.),
                    Align2::CENTER_CENTER,
                    badge.to_string(),
                    bold(11.),
                    entry.color(),
                );
                cursor += 32.;
            }
            if let Some(from) = &entry.from {
                let old = from.file_name().unwrap_or_default().to_string_lossy();
                let (icon, color) = self.workbench_file_icon(&old);
                cp.text(
                    Pos2::new(cursor + 8., mid),
                    Align2::CENTER_CENTER,
                    icon.to_string(),
                    seti_font(18.),
                    color,
                );
                cursor += 20.;
                let old = if dir.is_empty() {
                    old.into_owned()
                } else {
                    format!("{old}  {dir}")
                };
                let end = (cursor + text_width(&cp, &old, font(13.))).min(right);
                if end > cursor {
                    label(
                        &cp,
                        rect(cursor, mid - 12., right - cursor, 22.),
                        &old,
                        font(13.),
                        FG_DIM(),
                    );
                    cp.line_segment(
                        [Pos2::new(cursor, mid), Pos2::new(end, mid)],
                        Stroke::new(1., FG_DIM()),
                    );
                }
            }
            if fold.clicked() {
                let k = (entry.group, entry.path.clone());
                if closed {
                    v.collapsed.remove(&k);
                } else {
                    v.collapsed.insert(k);
                }
                ui.ctx().request_repaint();
            }
            if icons > 0
                && button(
                    ui,
                    &cp,
                    cid,
                    head.right() - 22.,
                    mid,
                    icons::GO_TO_FILE,
                    "Open File",
                )
            {
                action = Some((i, Action::File));
            }
            if icons == 2
                && button(
                    ui,
                    &cp,
                    cid,
                    head.right() - 49.,
                    mid,
                    if entry.index() {
                        '\u{eb3b}'
                    } else {
                        icons::ADD
                    },
                    if entry.index() {
                        "Unstage Changes"
                    } else {
                        "Stage Changes"
                    },
                )
            {
                action = Some((i, Action::Toggle));
            }
            paper.rect_stroke(
                card,
                6,
                Stroke::new(
                    1.,
                    if selected {
                        controls::focus_border()
                    } else {
                        BORDER()
                    },
                ),
                StrokeKind::Inside,
            );
        }
        if data.values.len() > 48 {
            data.values.retain(|i, _| keep.contains(i));
        }
        if !data.sent.is_empty() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(40));
        }
        scrollbar(ui, id.with("blocks"), port, total, &mut v.offset);
        action
    }
}
struct Code<'a> {
    body: Rect,
    entry: &'a Entry,
    extension: &'a str,
    x_scroll: f32,
    colorize: bool,
    changeable: bool,
}

fn line_job(snapshot: &syntax::Snapshot, n: usize) -> Option<egui::text::LayoutJob> {
    let range = snapshot.line_bytes(n)?;
    if range.is_empty() {
        return None;
    }
    let job = &snapshot.job;
    let mut row = egui::text::LayoutJob::default();
    let start = job
        .sections
        .partition_point(|s| s.byte_range.end.0 <= range.start);
    let end = range.start + job.text[range.clone()].floor_char_boundary(10_000);
    for piece in &job.sections[start..] {
        if piece.byte_range.start.0 >= end {
            break;
        }
        let span = piece.byte_range.start.0.max(range.start)..piece.byte_range.end.0.min(end);
        if span.is_empty() {
            continue;
        }
        row.append(&job.text[span], 0., piece.format.clone());
    }
    Some(row)
}

impl Code<'_> {
    fn draw(&self, ui: &mut Ui, p: &egui::Painter, id: egui::Id, model: &Loaded) -> Option<Action> {
        let body = self.body;
        let p = p.with_clip_rect(p.clip_rect().intersect(body));
        let h = editor_line_height();
        let values = &model.contents;
        let left = model
            .style
            .before
            .get(&values.before, self.extension, self.colorize);
        let right = model
            .style
            .after
            .get(&values.after, self.extension, self.colorize);
        let active = self.changeable && !self.entry.index() && self.entry.code != 'D';
        let stage = self.changeable
            && self.entry.code != '?'
            && self.entry.code != 'D'
            && self.entry.code != 'A';
        let space = if active { 35. } else { 0. };
        let base = body.left() + space;
        let width = (body.width() - space) / if model.side { 2. } else { 1. };
        let split = base + width;
        let cell = text_width(&p, "M", editor_mono());
        let mut action = None;
        let start = ((p.clip_rect().top() - body.top()) / h).max(0.) as usize;
        let stop = (((p.clip_rect().bottom() - body.top()) / h).ceil().max(0.) as usize)
            .min(model.layout.rows.len());
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mut spans = HashSet::new();
        let rows = &model.layout.rows;
        for (n, row) in rows.iter().enumerate().take(stop).skip(start) {
            let y = body.top() + h * n as f32;
            let mid = y + h / 2.;
            let bounds = rect(body.left(), y, body.width(), h);
            if row.hidden > 0 {
                p.rect_filled(bounds, 0, PANEL_ALT());
                p.text(
                    bounds.center(),
                    Align2::CENTER_CENTER,
                    format!("{} unchanged lines", row.hidden),
                    font(12.),
                    FG_DIM(),
                );
                let response = ui
                    .interact(
                        bounds.intersect(p.clip_rect()),
                        id.with(("gap", n)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    let at = rows[..n]
                        .iter()
                        .rev()
                        .find_map(|r| r.new)
                        .map_or(0, |i| i + 1);
                    action = Some(Action::Fold(at));
                }
                continue;
            }
            let change = row.change.map(|i| {
                spans.insert(i);
                &values.script.changes[i]
            });
            let line = if model.side {
                row.old
            } else {
                row.new.or(row.old)
            };
            let positions = if model.side {
                [(line, true, base), (row.new, false, split)]
            } else {
                [(line, row.new.is_none(), base), (None, false, body.right())]
            };
            for (number, old, x) in positions.into_iter().take(if model.side { 2 } else { 1 }) {
                let col = rect(x + 72., y, width - 73., h);
                let Some(line) = number else {
                    diff::paint::hatch(&p, col);
                    continue;
                };
                let snapshot = if old { &left } else { &right };
                let Some(range) = snapshot.line_bytes(line) else {
                    continue;
                };
                let text = &snapshot.job.text[range];
                if let Some(change) = change {
                    p.rect_filled(col, 0, diff::paint::tint(old, false));
                    p.text(
                        Pos2::new(col.left() - 5., mid - 1.),
                        Align2::CENTER_CENTER,
                        if old { "−" } else { "+" },
                        editor_mono(),
                        FG_DIM(),
                    );
                    let other = if old {
                        change.new.start + line - change.old.start
                    } else {
                        change.old.start + line - change.new.start
                    };
                    let peer = if old { &right } else { &left };
                    let paired = if old {
                        change.new.contains(&other)
                    } else {
                        change.old.contains(&other)
                    };
                    let strong = if !paired && (change.old.is_empty() || change.new.is_empty()) {
                        p.rect_filled(col, 0, diff::paint::tint(old, true));
                        Vec::new()
                    } else if paired && let Some(b) = peer.line_bytes(other) {
                        let other_text = &peer.job.text[b];
                        Highlight::between(text, other_text, values.trim).removed
                    } else {
                        vec![0..text.chars().count()]
                    };
                    for span in strong {
                        let region = rect(
                            col.left() + span.start as f32 * cell - self.x_scroll,
                            y,
                            span.len() as f32 * cell,
                            h,
                        )
                        .intersect(col);
                        if region.is_positive() {
                            p.rect_filled(region, 0, diff::paint::tint(old, true));
                        }
                    }
                }
                if !old || model.side {
                    let active = if line == 0 { FG() } else { FG_DIM() };
                    p.text(
                        Pos2::new(col.left() - 10., mid - 1.),
                        Align2::RIGHT_CENTER,
                        (line + 1).to_string(),
                        editor_mono(),
                        if text.is_empty() {
                            FG_DISABLED()
                        } else {
                            active
                        },
                    );
                }
                if let Some(job) = line_job(snapshot, line) {
                    let text = p.layout_job(job);
                    p.with_clip_rect(col.intersect(p.clip_rect())).galley(
                        Pos2::new(col.left() - self.x_scroll, y),
                        text,
                        EDITOR_FG(),
                    );
                }
            }
            if let Some(pointer) =
                pointer.filter(|point| bounds.contains(*point) && p.clip_rect().contains(*point))
            {
                let response = ui
                    .interact(
                        bounds.intersect(p.clip_rect()),
                        id.with(("row", n)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::Text);
                if response.double_clicked() {
                    action = Some(Action::Open(row.new.or(row.old)));
                }
                if response.clicked() && pointer.x < base + 64. && pointer.x >= base {
                    action = Some(Action::Open(row.new.or(row.old)));
                }
            }
        }
        if model.side {
            vline(&p, body, split, BORDER());
        }
        for i in spans {
            let range = &model.layout.spans[i];
            let top = body.top() + range.start as f32 * h;
            let bottom = body.top() + range.end as f32 * h;
            if !active
                && (!stage
                    || !pointer
                        .is_some_and(|pos| body.contains(pos) && pos.y >= top && pos.y <= bottom))
            {
                continue;
            }
            let x = body.left() + 18.;
            let y = (top + bottom) * 0.5;
            let single = !(active && stage);
            let row = id.with(("block", i));
            p.line_segment(
                [Pos2::new(x, top), Pos2::new(x, bottom)],
                Stroke::new(2., BORDER()),
            );
            if active
                && button(
                    ui,
                    &p,
                    row,
                    x,
                    y - if single { 0. } else { 9. },
                    icons::DISCARD,
                    "Revert Block",
                )
            {
                action = Some(Action::Revert(i));
            }
            if stage
                && button(
                    ui,
                    &p,
                    row,
                    x,
                    y + if single { 0. } else { 9. },
                    if self.entry.index() {
                        '\u{eb3b}'
                    } else {
                        icons::ADD
                    },
                    if self.entry.index() {
                        "Unstage Change"
                    } else {
                        "Stage Change"
                    },
                )
            {
                action = Some(Action::Index(i));
            }
        }
        action
    }
}
