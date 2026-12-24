//! Native discovery is read-only. Do not import project code, run package
//! managers, or launch a test process until the user explicitly requests it.
use super::*;
use std::time::SystemTime;
use tree_sitter::Node;

#[derive(Default)]
pub(super) struct Discovery {
    cache: Cache,
    pending: Option<mpsc::Receiver<(Cache, Vec<Item>)>>,
    deadline: Option<Instant>,
    scope: Option<workspace::Scope>,
    last_edit: Option<Instant>,
}
type Cache = HashMap<PathBuf, (SystemTime, u64, Source, Vec<Item>)>;

impl Discovery {
    pub fn invalidate(&mut self) {
        self.deadline = Some(Instant::now() + Duration::from_millis(450));
    }
    pub fn refresh(&mut self) {
        self.cache.clear();
        self.deadline = Some(Instant::now());
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.deadline.is_some()
    }
}

impl VSCodeClone {
    pub(in crate::app) fn invalidate_tests(&mut self) {
        self.testing.discovery.invalidate();
    }

    pub(super) fn poll_discovery(&mut self, ctx: &egui::Context) {
        let discovery = &mut self.testing.discovery;
        if discovery
            .scope
            .as_ref()
            .is_none_or(|scope| scope.folders != self.scope.folders)
        {
            *discovery = Discovery {
                scope: Some(self.scope.clone()),
                deadline: Some(Instant::now()),
                ..Default::default()
            };
        }
        if discovery.last_edit != self.last_edit_at {
            discovery.last_edit = self.last_edit_at;
            if self
                .tabs
                .get(self.active_tab)
                .and_then(|t| t.path.as_deref())
                .is_some_and(candidate)
            {
                discovery.invalidate();
            }
        }
        if let Some(rx) = &discovery.pending {
            match rx.try_recv() {
                Ok((cache, items)) => {
                    discovery.cache = cache;
                    discovery.pending = None;
                    self.testing.native = items;
                    self.testing.rebuild();
                    ctx.request_repaint();
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(60));
                    return;
                }
                Err(_) => {
                    discovery.pending = None;
                }
            }
        }
        if let Some(at) = discovery.deadline {
            let now = Instant::now();
            if at > now {
                ctx.request_repaint_after(at - now);
                return;
            }
            let scope = self.scope.clone();
            let documents = self
                .tabs
                .iter()
                .chain(self.grid.other_tabs())
                .filter_map(|tab| {
                    let path = tab.path.as_ref()?;
                    (candidate(path)
                        && tab.editable()
                        && tab.dirty()
                        && tab.content.len() <= MAX_FILE)
                        .then(|| (path.clone(), tab.content.clone()))
                })
                .collect();
            discovery.deadline = None;
            let cache = std::mem::take(&mut discovery.cache);
            let (tx, rx) = mpsc::channel();
            discovery.pending = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(scan(scope, documents, cache));
                ctx.request_repaint();
            });
        }
    }
}

const MAX_FILE: usize = 2 * 1024 * 1024;
fn candidate(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
    {
        "py" => {
            name.starts_with("test") || name.ends_with("_test.py") || name.ends_with("_tests.py")
        }
        "go" => name.ends_with("_test.go"),
        "rs" => true,
        "js" | "jsx" | "mjs" | "cjs" | "tsx" | "ts" | "cts" | "mts" => {
            name.starts_with("test.")
                || name.contains(".test.")
                || name.contains(".spec.")
                || name.ends_with("-test.js")
                || path.components().any(|part| {
                    matches!(
                        part.as_os_str().to_str(),
                        Some("__tests__" | "test" | "tests")
                    )
                })
        }
        _ => false,
    }
}

fn nearest(root: &Path, path: &Path, files: &[&str]) -> Option<PathBuf> {
    path.parent()?
        .ancestors()
        .take_while(|dir| dir.starts_with(root))
        .find(|dir| files.iter().any(|f| dir.join(f).is_file()))
        .map(PathBuf::from)
}

fn source(root: &Path, path: &Path, packages: &mut HashMap<PathBuf, Runner>) -> Option<Source> {
    let (dir, runner) = match path.extension()?.to_str()? {
        "py" => (
            nearest(
                root,
                path,
                &["pytest.ini", "pyproject.toml", "setup.cfg", "tox.ini"],
            )
            .unwrap_or_else(|| root.into()),
            Runner::Pytest,
        ),
        "go" => (path.parent()?.to_owned(), Runner::Go),
        "rs" => (nearest(root, path, &["Cargo.toml"])?, Runner::Cargo),
        _ => {
            let project = nearest(root, path, &["package.json"]).unwrap_or_else(|| root.into());
            let runner = *packages.entry(project.clone()).or_insert_with(|| {
                let file = project.join("package.json");
                let manifest = fs::metadata(&file)
                    .ok()
                    .filter(|m| m.len() <= MAX_FILE as u64 && m.is_file())
                    .and_then(|_| fs::read_to_string(file).ok())
                    .unwrap_or_default();
                if manifest.contains("vitest") {
                    Runner::Vitest
                } else if manifest.contains("jest") {
                    Runner::Jest
                } else {
                    Runner::Node
                }
            });
            (project, runner)
        }
    };
    Some(Source::Native(dir, runner))
}

fn scan(
    scope: workspace::Scope,
    documents: HashMap<PathBuf, String>,
    mut cache: Cache,
) -> (Cache, Vec<Item>) {
    let mut next = Cache::new();
    let mut items = Vec::new();
    let mut packages = HashMap::new();
    for folder in &scope.folders {
        let root = &folder.path;
        let walker = ignore::WalkBuilder::new(root)
            .follow_links(false)
            .max_filesize(Some(MAX_FILE as u64))
            .filter_entry(|e| {
                e.depth() == 0
                    || !matches!(
                        e.file_name().to_str(),
                        Some(
                            ".git"
                                | "node_modules"
                                | "target"
                                | "venv"
                                | ".venv"
                                | "__pycache__"
                                | "vendor"
                                | "coverage"
                                | "dist"
                                | "build"
                        )
                    )
            })
            .build();
        for entry in walker.flatten() {
            let path = entry.path();
            if !entry.file_type().is_some_and(|t| t.is_file())
                || !candidate(path)
                || scope.root(path) != Some(root)
            {
                continue;
            }
            let Some(source) = source(root, path, &mut packages) else {
                continue;
            };
            let Ok(meta) = entry.metadata() else { continue };
            if meta.len() > MAX_FILE as u64 {
                continue;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if let Some(text) = documents.get(path) {
                items.extend(collect(path, text, source));
                continue;
            }
            let found = if let Some((_, _, _, found)) =
                cache.remove(path).filter(|(time, len, previous, _)| {
                    *time == modified && *len == meta.len() && *previous == source
                }) {
                found
            } else {
                let Ok(text) = fs::read_to_string(path) else {
                    continue;
                };
                collect(path, &text, source.clone())
            };
            items.extend(found.iter().cloned());
            next.insert(path.to_owned(), (modified, meta.len(), source, found));
        }
    }
    (next, items)
}

fn field<'a>(node: Node<'_>, field: &str, content: &'a str) -> Option<&'a str> {
    content.get(node.child_by_field_name(field)?.byte_range())
}
fn rust_test(node: Node<'_>, text: &str) -> bool {
    let mut prev = node.prev_named_sibling();
    while let Some(token) = prev {
        match token.kind() {
            "attribute_item" => {
                let name = text[token.byte_range()]
                    .trim_start_matches("#[")
                    .split(['(', ']'])
                    .next()
                    .unwrap_or("")
                    .trim();
                if name == "test" || name.ends_with("::test") || name == "rstest" {
                    return true;
                }
            }
            "line_comment" | "block_comment" => {}
            _ => break,
        }
        prev = token.prev_named_sibling();
    }
    false
}
fn js_call(node: Node<'_>, text: &str) -> Option<(String, bool)> {
    let callee = field(node, "function", text)?;
    let mut parts = callee.split('.');
    let name = parts.next()?;
    let group = matches!(name, "describe" | "suite");
    if !group && !matches!(name, "it" | "test" | "specify") {
        return None;
    }
    if !parts.all(|s| {
        matches!(
            s,
            "skip" | "todo" | "only" | "concurrent" | "fails" | "sequential"
        )
    }) {
        return None;
    }
    let first = node.child_by_field_name("arguments")?.named_child(0)?;
    if !matches!(first.kind(), "string" | "template_string") {
        return None;
    }
    let raw = text.get(first.byte_range())?;
    if raw.len() < 2 || raw.contains("${") {
        return None;
    }
    let label = serde_json::from_str::<String>(raw)
        .unwrap_or_else(|_| raw[1..raw.len() - 1].replace("\\'", "'"));
    Some((label, group))
}

struct Visitor<'a> {
    file: &'a Path,
    text: &'a str,
    runner: Runner,
    parents: Vec<String>,
    file_id: Id,
    out: Vec<Item>,
}
impl Visitor<'_> {
    fn inspect(&self, node: Node<'_>) -> Option<(String, bool)> {
        let name = || field(node, "name", self.text);
        match (self.runner, node.kind()) {
            (Runner::Cargo, "function_item") if rust_test(node, self.text) => {
                Some((name()?.into(), false))
            }
            (Runner::Cargo, "mod_item") => Some((name()?.into(), true)),
            (Runner::Pytest | Runner::Unittest, "class_definition")
                if name()?.starts_with("Test")
                    || field(node, "superclasses", self.text)
                        .is_some_and(|s| s.contains("TestCase")) =>
            {
                Some((name()?.into(), true))
            }
            (Runner::Pytest | Runner::Unittest, "function_definition")
                if name()?.starts_with("test") =>
            {
                Some((name()?.into(), false))
            }
            (Runner::Go, "function_declaration")
                if name()?
                    .strip_prefix("Test")
                    .is_some_and(|rest| rest.chars().next().is_none_or(|c| !c.is_lowercase()))
                    && name()? != "TestMain" =>
            {
                Some((name()?.into(), false))
            }
            (Runner::Node | Runner::Jest | Runner::Vitest, "call_expression") => {
                js_call(node, self.text)
            }
            _ => None,
        }
    }
    fn visit(&mut self, node: Node<'_>, depth: usize) {
        if depth > 100 {
            return;
        }
        let group = if let Some((label, branch)) = self.inspect(node) {
            let mut id = self.file_id.clone();
            id.ids.extend(self.parents.iter().cloned());
            id.ids.push(label.clone());
            let mut item = Item::new(id, label.clone(), Some(self.file.into()));
            item.line = Some(node.start_position().row);
            item.column = self.text[..node.start_byte()]
                .rsplit('\n')
                .next()
                .unwrap_or("")
                .encode_utf16()
                .count();
            item.end = node.end_position().row;
            item.branch = branch;
            self.parents.push(label);
            item.selector = self.parents.join(match self.runner {
                Runner::Unittest => ".",
                Runner::Pytest | Runner::Cargo => "::",
                _ => " ",
            });
            let start = self.out.len();
            self.out.push(item);
            if !branch {
                self.parents.pop();
                return;
            }
            Some(start)
        } else {
            if matches!(
                node.kind(),
                "function_item"
                    | "function_definition"
                    | "class_definition"
                    | "string"
                    | "string_literal"
                    | "comment"
            ) {
                return;
            }
            None
        };
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            self.visit(child, depth + 1);
        }
        if let Some(start) = group {
            self.parents.pop();
            if self.out.len() == start + 1 {
                self.out.pop();
            }
        }
    }
}
pub(super) fn collect(path: &Path, text: &str, mut source: Source) -> Vec<Item> {
    let Source::Native(root, runner) = &mut source else {
        return Vec::new();
    };
    if *runner == Runner::Cargo && !text.contains("test") {
        return Vec::new();
    }
    if *runner == Runner::Pytest
        && text.contains("TestCase")
        && !text.contains("pytest")
        && text.contains("unittest")
    {
        *runner = Runner::Unittest;
    }
    if text.contains("node:test") && matches!(runner, Runner::Jest | Runner::Vitest) {
        *runner = Runner::Node;
    }
    let Some(tree) = path
        .extension()
        .and_then(|s| s.to_str())
        .and_then(|ext| syntax::parse_tree(text, ext, None, Instant::now()))
    else {
        return Vec::new();
    };
    let relative = path.strip_prefix(&*root).unwrap_or(path);
    let label = relative.to_string_lossy().replace('\\', "/");
    let runner = *runner;
    let file_id = Id {
        source,
        ids: vec![label.clone()],
    };
    let mut file = Item::new(file_id.clone(), label, Some(path.to_owned()));
    file.branch = true;
    let mut visitor = Visitor {
        file: path,
        text,
        runner,
        parents: Vec::new(),
        file_id,
        out: vec![file],
    };
    visitor.visit(tree.root_node(), 0);
    if visitor.out.len() < 2 {
        visitor.out.clear();
    }
    visitor.out
}
