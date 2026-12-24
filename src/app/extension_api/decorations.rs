//! Decorations are attached to an editor view, never written into document
//! text. A type belongs to one extension. It may be shared across editors.
use super::*;
use std::{cell::RefCell, collections::BTreeMap, ops::Range, rc::Rc};
mod paint;
mod style;
pub(in crate::app) use paint::Plan;
use style::Style;

type Key = (String, String);
type Index<'a> = multicursor::TextIndex<'a>;

#[derive(Clone, Copy, Default, Debug)]
struct Affinity {
    start_closed: bool,
    end_closed: bool,
}
impl Affinity {
    fn from_options(value: &Value) -> Self {
        let behavior = value["rangeBehavior"].as_u64().unwrap_or_default();
        Self {
            start_closed: matches!(behavior, 1 | 3),
            end_closed: matches!(behavior, 1 | 2),
        }
    }
}

struct Definition {
    root: PathBuf,
    options: Value,
    affinity: Affinity,
}

struct Item {
    bytes: Range<usize>,
    hover: Rc<str>,
    options: Option<Value>,
}
struct Batch {
    items: Vec<Item>,
    affinity: Affinity,
}
#[derive(Default)]
struct View {
    file: String,
    batches: BTreeMap<Key, Batch>,
    cached: RefCell<Option<(u64, [u32; 3], Rc<Plan>)>>,
}

#[derive(Default)]
pub(in crate::app) struct Decorations {
    definitions: HashMap<Key, Definition>,
    views: HashMap<u64, View>,
    icons: style::Icons,
}

// Convert UTF-16 offsets once, before any layout. Record surrogate positions
// so many decorations on the same long Unicode line stay inexpensive.
struct Coordinates<'a> {
    index: Index<'a>,
    extra: Vec<usize>,
}
impl<'a> Coordinates<'a> {
    fn new(text: &'a str) -> Self {
        let index = Index::new(text);
        let mut extra = Vec::new();
        if text.len() != index.len {
            for (i, ch) in text.chars().enumerate() {
                if ch.len_utf16() == 2 {
                    extra.push(i);
                }
            }
        }
        Self { index, extra }
    }
    fn at(&self, value: &Value) -> Option<usize> {
        let (line, column) = json_position(value)?;
        let start = self.index.start(line);
        let prior = self.extra.partition_point(|&x| x < start);
        let utf16 = (start + prior).saturating_add(column);
        let mut low = start;
        let mut high = self.index.end(line);
        if self.extra.is_empty() {
            return Some(self.index.byte(utf16.min(high)));
        }
        while low < high {
            let mid = low + (high - low) / 2;
            if mid + self.extra.partition_point(|&x| x < mid) < utf16 {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        Some(self.index.byte(low))
    }
}

struct Change {
    old: Range<usize>,
    new_end: usize,
}
impl Change {
    fn between(old: &str, new: &str) -> Self {
        let prefix = old
            .bytes()
            .zip(new.bytes())
            .take_while(|(x, y)| x == y)
            .count();
        let start = old
            .floor_char_boundary(prefix)
            .min(new.floor_char_boundary(prefix));
        let suffix = old[start..]
            .bytes()
            .rev()
            .zip(new[start..].bytes().rev())
            .take_while(|(x, y)| x == y)
            .count();
        let tail = old.len() - old.ceil_char_boundary(old.len() - suffix);
        Self {
            old: start..old.len() - tail,
            new_end: new.len() - tail,
        }
    }
    fn adjust(&self, bytes: &mut Range<usize>, affinity: Affinity) {
        let point = |pos: usize, right: bool| {
            if pos < self.old.start {
                pos
            } else if pos > self.old.end {
                self.new_end + (pos - self.old.end)
            } else if self.old.is_empty() {
                if right { self.new_end } else { pos }
            } else if pos == self.old.start {
                self.old.start
            } else if pos == self.old.end || right {
                self.new_end
            } else {
                self.old.start
            }
        };
        let start = point(bytes.start, affinity.start_closed);
        let end = point(bytes.end, !affinity.end_closed);
        *bytes = start..end.max(start);
    }
}

impl Decorations {
    pub(in crate::app) fn remove(&mut self, owner: &str) {
        self.definitions.retain(|key, _| key.0 != owner);
        self.views.retain(|_, view| {
            view.batches.retain(|key, _| key.0 != owner);
            view.cached.take();
            !view.batches.is_empty()
        });
        self.icons.clear();
    }
    fn dispose(&mut self, key: &Key) {
        self.definitions.remove(key);
        self.views.retain(|_, view| {
            if view.batches.remove(key).is_some() {
                view.cached.take();
            }
            !view.batches.is_empty()
        });
    }
    fn set(&mut self, key: Key, file: &str, id: u64, text: &str, items: &[Value]) {
        let Some(def) = self.definitions.get(&key) else {
            return;
        };
        if items.is_empty() {
            if let Some(view) = self.views.get_mut(&id) {
                view.batches.remove(&key);
                view.cached.take();
                if view.batches.is_empty() {
                    self.views.remove(&id);
                }
            }
            return;
        }
        let positions = Coordinates::new(text);
        let view = self.views.entry(id).or_default();
        if view.file != file {
            view.batches.clear();
            view.file = file.into();
        }
        let occupied: usize = view
            .batches
            .iter()
            .filter(|(k, _)| **k != key)
            .map(|(_, b)| b.items.len())
            .sum();
        let mut batch = Batch {
            items: Vec::new(),
            affinity: def.affinity,
        };
        for item in items.iter().take(65_536usize.saturating_sub(occupied)) {
            let (Some(a), Some(b)) = (
                positions.at(&item["range"]["start"]),
                positions.at(&item["range"]["end"]),
            ) else {
                continue;
            };
            batch.items.push(Item {
                bytes: a.min(b)..a.max(b),
                hover: item["hover"].as_str().unwrap_or_default().into(),
                options: item.get("options").filter(|v| v.is_object()).cloned(),
            });
        }
        view.batches.insert(key, batch);
        view.cached.take();
    }
    pub(super) fn update(
        &mut self,
        model: &crate::exthost::Model,
        editors: &[Value],
        changes: &[Value],
    ) {
        self.views.retain(|id, view| {
            if !editors
                .iter()
                .any(|ed| ed["view"] == *id && ed["file"] == view.file)
            {
                return false;
            }
            let Some(new) = changes.iter().find(|change| change["file"] == view.file) else {
                return true;
            };
            let Some(old) = model.get(&view.file) else {
                return false;
            };
            if new["language"] != old["language"] {
                return false;
            }
            let (Some(before), Some(after)) = (old["text"].as_str(), new["text"].as_str()) else {
                return false;
            };
            if before != after {
                let change = Change::between(before, after);
                for batch in view.batches.values_mut() {
                    for item in &mut batch.items {
                        change.adjust(&mut item.bytes, batch.affinity);
                    }
                }
                view.cached.take();
            }
            true
        });
    }
    pub(in crate::app) fn plan(&self, ui: &Ui, tab: &EditorTab) -> Option<Rc<Plan>> {
        let view = self.views.get(&tab.view_id)?;
        if uri(tab).as_deref() != Some(&view.file) {
            return None;
        }
        let revision = theme_revision();
        let size = [
            editor_font_size().to_bits(),
            editor_line_height().to_bits(),
            ui.ctx().pixels_per_point().to_bits(),
        ];
        let mut cache = view.cached.borrow_mut();
        if let Some((r, s, plan)) = cache.as_ref()
            && *r == revision
            && *s == size
        {
            return Some(plan.clone());
        }
        let mut plan = Plan::default();
        let index = Index::new(&tab.content);
        for (key, batch) in &view.batches {
            let Some(def) = self.definitions.get(key) else {
                continue;
            };
            let style = Rc::new(Style::new(ui, def, None, &self.icons));
            for item in &batch.items {
                let appearance = if let Some(render) = &item.options {
                    Rc::new(Style::new(ui, def, Some(render), &self.icons))
                } else {
                    style.clone()
                };
                plan.add(&index, item, appearance);
            }
        }
        plan.finish();
        let plan = Rc::new(plan);
        *cache = Some((revision, size, plan.clone()));
        Some(plan)
    }
}

impl VSCodeClone {
    pub(in crate::app) fn decoration_message(&mut self, owner: &str, msg: &Value) {
        let Some(id) = msg["key"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 256)
        else {
            return;
        };
        let key = (owner.to_owned(), id.to_owned());
        match msg["type"].as_str().unwrap_or_default() {
            "defineDecorations" => {
                let Some(info) = self
                    .extension_host
                    .infos
                    .iter()
                    .find(|info| info.id == owner)
                else {
                    return;
                };
                if self.decorations.definitions.len() >= 8192 {
                    return;
                }
                let options = msg["options"].clone();
                let definition = Definition {
                    root: info.root.clone(),
                    affinity: Affinity::from_options(&options),
                    options,
                };
                self.decorations.dispose(&key);
                self.decorations.definitions.insert(key, definition);
            }
            "disposeDecorations" => self.decorations.dispose(&key),
            "editorDecorations" => {
                let (Some(file), Some(view), Some(version), Some(items)) = (
                    msg["file"].as_str(),
                    msg["view"].as_u64(),
                    msg["version"].as_u64(),
                    msg["items"].as_array(),
                ) else {
                    return;
                };
                let Some((group, index)) = self.extension_view(file, Some(view)) else {
                    return;
                };
                if self.group(group).1 != index {
                    return;
                }
                let Some(doc) = self
                    .extension_host
                    .model
                    .get(file)
                    .filter(|d| d["version"] == version)
                else {
                    return;
                };
                let Some(text) = doc["text"].as_str() else {
                    return;
                };
                self.decorations.set(key, file, view, text, items);
            }
            _ => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn emoji_and_combining_marks_are_mapped_from_utf16() {
        let text = "a🌲b\nø\u{301}😀abc\n";
        let c = Coordinates::new(text);
        for (row, col, want) in [
            (0, 0, 0),
            (0, 2, 5),
            (0, 3, 5),
            (0, 4, 6),
            (1, 0, 7),
            (1, 2, 11),
            (1, 4, 15),
            (10, 44, text.len()),
        ] {
            assert_eq!(
                c.at(&json!({"line":row,"character":col})),
                Some(want),
                "{row}:{col}"
            );
        }
    }
    #[test]
    fn all_four_edge_behaviors_match_insertion_affinity() {
        for (n, at_start, at_end) in [
            (0, 1..5, 1..5),
            (1, 2..5, 1..4),
            (2, 1..5, 1..4),
            (3, 2..5, 1..5),
        ] {
            let rule = Affinity::from_options(&json!({"rangeBehavior":n}));
            for (now, want) in [
                ("aXbcd!", at_start),
                ("abcdX!", at_end),
                ("abXcd!", 1..5),
                ("Xabcd!", 2..5),
                ("abcd!X", 1..4),
            ] {
                let mut span = 1..4;
                Change::between("abcd!", now).adjust(&mut span, rule);
                assert_eq!(span, want, "behavior {n}, {now}");
            }
        }
    }
    #[test]
    fn split_views_and_extension_types_have_independent_lifetimes() {
        let mut state = Decorations::default();
        let item =
            json!({"range":{"start":{"line":0,"character":1},"end":{"line":0,"character":3}}});
        for owner in ["ext1", "ext2"] {
            let key = (owner.to_owned(), "type".into());
            state.definitions.insert(
                key.clone(),
                Definition {
                    options: Value::Null,
                    root: PathBuf::new(),
                    affinity: Affinity::default(),
                },
            );
            for view in [1, 2] {
                state.set(
                    key.clone(),
                    "demo",
                    view,
                    "a😀b",
                    std::slice::from_ref(&item),
                );
            }
        }
        let key = ("ext1".into(), "type".into());
        state.set(key.clone(), "demo", 1, "a😀b", &[]);
        assert_eq!(state.views[&1].batches.len(), 1);
        assert_eq!(state.views[&2].batches[&key].items[0].bytes, 1..5);
        let mut model = crate::exthost::Model::default();
        let before = json!({"file":"demo","text":"a😀b","language":"js"});
        model.update(
            HashSet::from(["demo".into()]),
            vec![before],
            Value::Null,
            None,
        );
        state.update(
            &model,
            &[json!({"view":2,"file":"demo"})],
            &[json!({"file":"demo","text":"Aλa😀b","language":"js"})],
        );
        assert!(!state.views.contains_key(&1));
        assert_eq!(state.views[&2].batches[&key].items[0].bytes, 4..8);
        state.remove("ext2");
        assert_eq!(state.views[&2].batches.len(), 1);
        state.dispose(&key);
        assert!(state.views.is_empty());
    }
}
