use super::*;

#[derive(Default)]
pub(super) struct Tree {
    pub table: bool,
    pub collapse_all: bool,
    pub hide: [bool; 3],
    pub hide_excluded: bool,
    pub active_only: bool,
    collapsed: HashSet<PathBuf>,
    selected: Option<usize>,
    scroll: f32,
}
impl Tree {
    pub(super) fn reset(&mut self) {
        self.scroll = 0.;
        self.selected = None;
    }
}

pub(super) struct Issue {
    file: PathBuf,
    untitled: Option<u64>,
    line: usize,
    column: usize,
    level: u64,
    message: String,
}

struct Filter {
    include: globset::GlobSet,
    exclude: globset::GlobSet,
    yes: Vec<String>,
    no: Vec<String>,
}
impl Filter {
    fn new(text: &str, mut exclude: Vec<String>) -> Self {
        let mut include = Vec::new();
        let mut yes = Vec::new();
        let mut no = Vec::new();
        for part in search::split_patterns(text) {
            let filter = part.strip_prefix('!').unwrap_or(&part);
            let negative = filter.len() != part.len();
            if filter.contains(['*', '?', '{', '[']) {
                if negative {
                    exclude.push(filter.into());
                } else {
                    include.push(filter.into());
                }
            } else if !filter.is_empty() {
                if negative {
                    no.push(filter.to_lowercase());
                } else {
                    yes.push(filter.to_lowercase());
                }
            }
        }
        Self {
            include: search::globs(include).unwrap_or_else(|_| globset::GlobSet::empty()),
            exclude: search::globs(exclude).unwrap_or_else(|_| globset::GlobSet::empty()),
            yes,
            no,
        }
    }
    fn matches(&self, path: &Path, issue: &Issue) -> bool {
        if self.exclude.is_match(path) || (!self.include.is_empty() && !self.include.is_match(path))
        {
            return false;
        }
        if self.yes.is_empty() && self.no.is_empty() {
            return true;
        }
        let text = format!("{} {}", path.display(), issue.message).to_lowercase();
        !self.no.iter().any(|item| text.contains(item))
            && (self.yes.is_empty() || self.yes.iter().any(|item| text.contains(item)))
    }
}

impl VSCodeClone {
    // Only inspect already parsed background documents. Enumerating problems
    // in the status bar must not force parsing the entire restored session.
    fn visit_issues(&self, mut visit: impl FnMut(&Path, Option<u64>, usize, usize, u64, &str)) {
        let mut visited = HashSet::new();
        let active = self.tabs.get(self.active_tab);
        for tab in active
            .into_iter()
            .chain(self.tabs.iter().chain(&self.right_tabs))
            .filter(|t| t.editable())
        {
            let file = tab.path.as_deref().unwrap_or_else(|| Path::new(&tab.title));
            if !visited.insert(file) {
                continue;
            }
            let ext = Self::syntax_extension_for(tab);
            let parsed = if active.is_some_and(|a| a.view_id == tab.view_id) {
                tab.syntax.get(
                    &tab.content,
                    &ext,
                    self.custom_setting("editor.bracketPairColorization.enabled", true),
                )
            } else if let Some(value) = tab.syntax.current(&tab.content, &ext) {
                value
            } else {
                continue;
            };
            for (line, col, text) in &parsed.diagnostics {
                let offset = parsed
                    .line_bytes(*line)
                    .map(|range| {
                        tab.content[range]
                            .chars()
                            .take(*col)
                            .map(char::len_utf16)
                            .sum()
                    })
                    .unwrap_or(*col);
                visit(
                    file,
                    tab.path.is_none().then_some(tab.view_id),
                    *line,
                    offset,
                    1,
                    text,
                );
            }
        }
        for group in [
            &self.lsp_diagnostics,
            &self.task_diagnostics,
            &self.extension_diagnostics,
        ] {
            for (file, items) in group {
                for (line, col, _, _, text, severity) in items {
                    visit(file, None, *line, *col, *severity, text);
                }
            }
        }
    }
    pub(in crate::app) fn problem_totals(&self) -> (usize, usize) {
        let mut errors = 0;
        let mut warnings = 0;
        self.visit_issues(|_, _, _, _, level, _| match level {
            1 => errors += 1,
            2 => warnings += 1,
            _ => {}
        });
        (errors, warnings)
    }

    pub(super) fn panel_problems(&self) -> Vec<Issue> {
        let mut items = Vec::new();
        self.visit_issues(|path, view, line, column, level, message| {
            items.push(Issue {
                file: path.to_owned(),
                untitled: view,
                line,
                column,
                level,
                message: message.to_owned(),
            })
        });
        items.sort_by(|a, b| {
            a.file
                .cmp(&b.file)
                .then(a.line.cmp(&b.line))
                .then(a.column.cmp(&b.column))
                .then(a.level.cmp(&b.level))
                .then(a.message.cmp(&b.message))
        });
        items.dedup_by(|a, b| {
            a.file == b.file && a.line == b.line && a.column == b.column && a.message == b.message
        });
        items
    }

    fn open_issue(&mut self, issue: &Issue) {
        let address = picker::Address::new(issue.line as i64 + 1, issue.column as i64 + 1);
        if let Some(view) = issue.untitled {
            let side = self.right_tabs.iter().any(|t| t.view_id == view);
            if side {
                self.swap_editor_groups();
                self.focused_editor_group = self.groups_swapped as usize;
            }
            if let Some(i) = self.tabs.iter().position(|t| t.view_id == view) {
                self.select_tab(i);
                self.goto_address(address);
            }
            if side {
                self.swap_editor_groups();
            }
        } else {
            self.open_at(issue.file.clone(), Some(address), false);
        }
        self.editor_focus_request = true;
        self.panel.focused = false;
        self.panel_maximized = false;
    }

    pub(super) fn draw_problems(&mut self, ui: &mut Ui, mut body: Rect, issues: &[Issue]) {
        let p = ui.painter().clone();
        let focused = self.panel.focused && !ui.memory(|m| m.has_focus(field_id(0)));
        let active = self.tabs.get(self.active_tab);
        let excluded = if self.panel.problems.hide_excluded {
            self.explorer_exclusions()
        } else {
            Vec::new()
        };
        let filter = Filter::new(&self.panel.filters[0], excluded);
        let tree = &mut self.panel.problems;
        let filtered = issues
            .iter()
            .filter(|issue| {
                !tree.hide[issue.level.clamp(1, 3) as usize - 1]
                    && (!tree.active_only
                        || active.is_some_and(|t| {
                            t.path.as_deref() == Some(issue.file.as_path())
                                || Some(t.view_id) == issue.untitled
                        }))
                    && filter.matches(self.scope.relative(&issue.file), issue)
            })
            .collect::<Vec<_>>();
        if tree.collapse_all {
            tree.collapsed
                .extend(filtered.iter().map(|item| item.file.clone()));
            tree.collapse_all = false;
            tree.reset();
        }
        if filtered.is_empty() {
            let text = if issues.is_empty() {
                "No problems have been detected in the workspace."
            } else {
                "No results found with provided filter criteria."
            };
            let galley = p.layout(
                text.to_owned(),
                font(13.),
                FG(),
                (body.width() - 40.).max(16.),
            );
            p.galley(body.min + Vec2::new(20., 1.), galley, FG());
            if focused {
                p.rect_stroke(
                    body,
                    0,
                    Stroke::new(1., controls::focus_border()),
                    StrokeKind::Inside,
                );
            }
            return;
        }
        let mut rows = Vec::new();
        for group in filtered.chunk_by(|a, b| a.file == b.file) {
            if !tree.table {
                rows.push((group[0], group.len()));
                if tree.collapsed.contains(&group[0].file) {
                    continue;
                }
            }
            rows.extend(group.iter().map(|issue| (*issue, 0)));
        }
        let wide = tree.table && body.width() > 430.;
        if wide {
            let header = Rect::from_min_size(body.min, Vec2::new(body.width(), 22.));
            p.rect_filled(header, 0, PANEL_ALT());
            for (x, title) in [
                (32., "Message"),
                (body.width() * 0.58, "File"),
                (body.width() - 112., "Position"),
            ] {
                p.text(
                    header.left_center() + Vec2::new(x, -2.),
                    Align2::LEFT_CENTER,
                    title,
                    bold(12.),
                    FG(),
                );
            }
            body.min.y += 22.;
        }
        let row_h = 22.;
        let total = rows.len() as f32 * row_h;
        let max = rows.len() - 1;
        let mut toggle = None;
        let mut open = None;
        let selected = tree.selected.unwrap_or(0).min(max);
        if let Some(key) = self.panel.key {
            let (item, n) = rows[selected];
            let page = (body.height() / row_h).floor() as usize;
            let i = match key {
                Key::ArrowUp => selected.saturating_sub(1),
                Key::ArrowDown => {
                    if tree.selected.is_none() {
                        0
                    } else {
                        (selected + 1).min(max)
                    }
                }
                Key::Home => 0,
                Key::End => max,
                Key::PageUp => selected.saturating_sub(page),
                Key::PageDown => (selected + page).min(max),
                Key::ArrowLeft if !tree.table && n == 0 => rows[..selected]
                    .iter()
                    .rposition(|(_, n)| *n > 0)
                    .unwrap_or(0),
                Key::ArrowLeft | Key::ArrowRight if n > 0 => {
                    if tree.collapsed.contains(&item.file) == (key == Key::ArrowRight) {
                        toggle = Some(item.file.clone());
                        selected
                    } else if key == Key::ArrowRight {
                        (selected + 1).min(max)
                    } else {
                        selected
                    }
                }
                Key::Enter | Key::Space => {
                    if n == 0 {
                        open = Some(item);
                    } else {
                        toggle = Some(item.file.clone());
                    }
                    selected
                }
                Key::C => {
                    ui.ctx().copy_text(if n == 0 {
                        item.message.clone()
                    } else {
                        item.file.display().to_string()
                    });
                    selected
                }
                _ => selected,
            };
            tree.selected = Some(i);
            tree.scroll = tree
                .scroll
                .min(i as f32 * row_h)
                .max((i + 1) as f32 * row_h - body.height());
        }
        if ui.rect_contains_pointer(body) {
            tree.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        tree.scroll = tree.scroll.clamp(0., (total - body.height()).max(0.));
        let first = (tree.scroll / row_h) as usize;
        let limit = (body.height() / row_h).ceil().max(0.) as usize + 1;
        let p = p.with_clip_rect(body);
        for (i, &(issue, n)) in rows.iter().enumerate().skip(first).take(limit) {
            let row = Rect::from_min_size(
                body.min + Vec2::Y * (i as f32 * row_h - tree.scroll),
                Vec2::new(body.width() - 5., row_h),
            );
            let hit = row.intersect(body);
            if !hit.is_positive() {
                continue;
            }
            let resp = ui.interact(hit, ui.scope_id().with(("problem", i)), Sense::click());
            if resp.clicked() {
                tree.selected = Some(i);
                if n > 0 {
                    toggle = Some(issue.file.clone());
                } else {
                    open = Some(issue);
                }
            }
            if tree.selected == Some(i) {
                p.rect_filled(row, 4, if focused { ACTIVE() } else { HOVER() });
                if focused {
                    p.rect_stroke(
                        row,
                        4,
                        Stroke::new(1., controls::focus_border()),
                        StrokeKind::Inside,
                    );
                }
            } else if resp.hovered() {
                p.rect_filled(row, 4, HOVER());
            }
            let file = self.scope.label_path(&issue.file);
            if n > 0 {
                let collapsed = tree.collapsed.contains(&issue.file);
                draw_group(&p, row, &file, collapsed, n);
            } else {
                draw_item(&p, row, issue, &file, wide, tree.table);
                resp.on_hover_text(&issue.message);
            }
        }
        controls::scrollbar(
            ui,
            ui.scope_id().with("problem-scroll"),
            body,
            total,
            &mut tree.scroll,
        );
        if let Some(path) = toggle {
            if !tree.collapsed.remove(&path) {
                tree.collapsed.insert(path);
            }
            ui.ctx().request_repaint();
        }
        if let Some(issue) = open {
            self.open_issue(issue);
        }
    }
}
fn draw_group(p: &egui::Painter, row: Rect, file: &Path, collapsed: bool, count: usize) {
    let at = |x: f32| row.left_center() + Vec2::X * x;
    p.text(
        at(15.),
        Align2::CENTER_CENTER,
        if collapsed {
            icons::CHEVRON_RIGHT
        } else {
            icons::CHEVRON_DOWN
        }
        .to_string(),
        font(16.),
        FG(),
    );
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let (icon, color) = file_icon(&name);
    p.text(
        at(34.),
        Align2::CENTER_CENTER,
        icon.to_string(),
        seti_font(16.),
        color,
    );
    let dir = file.parent().unwrap_or(Path::new("")).to_string_lossy();
    let heading = count.to_string();
    let w = (text_width(p, &heading, font(11.)) + 10.).max(18.);
    let end = row.width() - w - 18.;
    let mut x = 47.;
    for (title, size, fg) in [(name.as_ref(), 13., FG()), (dir.as_ref(), 11., FG_DIM())] {
        if title.is_empty() || x > end {
            continue;
        }
        label(
            p,
            Rect::from_min_max(
                row.min + Vec2::new(x, -2.),
                row.max - Vec2::new(row.width() - end, 2.),
            ),
            title,
            font(size),
            fg,
        );
        x = (x + text_width(p, title, font(size)) + 7.).min(end);
    }
    let badge = Rect::from_center_size(at(x + w / 2.), Vec2::new(w, 16.));
    p.rect_filled(badge, 8, ACTIVE());
    p.text(
        badge.center() - Vec2::Y,
        Align2::CENTER_CENTER,
        heading,
        font(11.),
        FG(),
    );
}

fn draw_item(p: &egui::Painter, row: Rect, issue: &Issue, file: &Path, wide: bool, flat: bool) {
    let (icon, color) = match issue.level {
        1 => (icons::ERROR, Color32::from_rgb(0xf1, 0x4c, 0x4c)),
        2 => (icons::WARNING, Color32::from_rgb(0xcc, 0xa7, 0x00)),
        _ => (icons::INFO, Color32::from_rgb(0x37, 0x94, 0xff)),
    };
    let x = if flat { 16. } else { 41. };
    p.text(
        row.left_center() + Vec2::X * x,
        Align2::CENTER_CENTER,
        icon.to_string(),
        font(16.),
        color,
    );
    let loc = format!("[Ln {}, Col {}]", issue.line + 1, issue.column + 1);
    let msg = issue.message.lines().next().unwrap_or_default();
    let from = x + 16.;
    let position = (row.width() - text_width(p, &loc, font(11.)) - 14.).max(from);
    let w = if wide { row.width() * 0.58 } else { position };
    let field = |x1: f32, x2: f32| {
        Rect::from_min_max(
            row.min + Vec2::new(x1, -2.),
            row.min + Vec2::new(x2, row.height() - 2.),
        )
    };
    label(p, field(from, w - 6.), msg, font(13.), FG());
    let loc_x = if wide {
        label(
            p,
            field(w, row.width() - 117.),
            &file.to_string_lossy(),
            font(12.),
            FG_DIM(),
        );
        row.width() - 107.
    } else {
        (from + text_width(p, msg, font(13.)) + 7.).min(position)
    };
    label(p, field(loc_x, row.width() - 8.), &loc, font(11.), FG_DIM());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn problem_filters_combine_messages_file_groups_and_exclusions() {
        let issue = Issue {
            file: "src/user.ts".into(),
            untitled: None,
            line: 0,
            column: 0,
            level: 2,
            message: "Missing fields".into(),
        };
        let test = |text: &str| Filter::new(text, vec![]).matches(&issue.file, &issue);
        assert!(test("MISsing, **/*.{js,ts}, !**/node_modules/**"));
        assert!(test("person, USER"));
        assert!(!test("missing, !**/src/**"));
        assert!(!test("**/*.rs"));
        assert!(!test("!fields"));
        assert!(!Filter::new("", vec!["src".into()]).matches(&issue.file, &issue));
    }
}
