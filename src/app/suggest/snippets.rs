//! Read language-specific and global VS Code snippet files as data. Nothing
//! in a snippet or its variables is evaluated as a command.
use super::*;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub(in crate::app) struct Template {
    pub name: String,
    pub prefix: String,
    pub description: String,
    pub origin: String,
    pub body: String,
}

fn body(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Array(lines) => Some(
            lines
                .iter()
                .map(Value::as_str)
                .collect::<Option<Vec<_>>>()?
                .join("\n"),
        ),
        _ => None,
    }
}
fn definitions(raw: &str, language: &str, origin: &str) -> Vec<Template> {
    let Some(Value::Object(values)) = preferences::parse_document(raw)
        .ok()
        .and_then(|doc| doc.to_serde_value())
    else {
        return vec![];
    };
    let mut result = vec![];
    for (name, v) in values {
        if let Some(scope) = v["scope"].as_str().filter(|s| !s.trim().is_empty()) {
            if !scope
                .split(',')
                .any(|s| s.trim() == language || s.trim() == "*")
            {
                continue;
            }
        }
        let Some(template) = body(&v["body"]) else {
            continue;
        };
        let prefixes = match &v["prefix"] {
            Value::String(s) => vec![s.as_str()],
            Value::Array(rows) => rows.iter().filter_map(Value::as_str).collect(),
            _ => vec![""],
        };
        let description = body(&v["description"]).unwrap_or_default();
        for prefix in prefixes {
            result.push(Template {
                prefix: prefix.into(),
                name: name.clone(),
                description: description.clone(),
                origin: origin.into(),
                body: template.clone(),
            });
        }
    }
    result
}

#[derive(Default)]
pub(super) struct Catalog {
    pub templates: Vec<Template>,
    loaded: Option<(Instant, String, Option<PathBuf>)>,
}

fn from_dir(dir: &Path, language: &str, workspace: bool) -> Vec<Template> {
    let Ok(entries) = fs::read_dir(dir) else {
        return vec![];
    };
    let mut out = vec![];
    let language_file = format!("{language}.json");
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !(name.ends_with(".code-snippets") || !workspace && name == language_file) {
            continue;
        }
        if !entry.file_type().is_ok_and(|kind| kind.is_file())
            || !entry.metadata().is_ok_and(|m| m.len() <= 2 * 1024 * 1024)
        {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        out.extend(definitions(
            &raw,
            language,
            if workspace {
                "Workspace Snippets"
            } else {
                "User Snippets"
            },
        ));
    }
    out
}

fn escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('$', "\\$")
        .replace('}', "\\}")
}

fn variables(text: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('$') {
        out.push_str(&rest[..i]);
        let escaped = rest[..i].bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1;
        rest = &rest[i + 1..];
        if escaped {
            out.push('$');
            continue;
        }
        let braced = rest.starts_with('{');
        let name = &rest[usize::from(braced)..];
        let end = name
            .find(|c: char| !(c.is_ascii_alphabetic() || c == '_'))
            .unwrap_or(name.len());
        if end > 0
            && (!braced || name[end..].starts_with('}'))
            && let Some((_, value)) = values.iter().find(|&&(key, _)| key == &name[..end])
        {
            out.push_str(&escape(value));
            rest = &name[end + usize::from(braced)..];
        } else {
            out.push('$');
        }
    }
    out.push_str(rest);
    out
}

fn adjust_indentation(text: &str, before: &str, tab_size: usize, spaces: bool) -> String {
    let margin = before.rsplit('\n').next().unwrap_or_default();
    let indent = &margin[..margin
        .find(|c| !matches!(c, ' ' | '\t'))
        .unwrap_or(margin.len())];
    let mut out = String::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
            if !line.is_empty() {
                out.push_str(indent);
            }
        }
        if spaces {
            let line_start = line.bytes().take_while(|&ch| ch == b'\t').count();
            out.push_str(&" ".repeat(line_start * tab_size));
            out.push_str(&line[line_start..]);
        } else {
            out.push_str(line);
        }
    }
    out
}

impl VSCodeClone {
    pub(in crate::app) fn refresh_snippets(&mut self, force: bool) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let language = picker::language_id(&Self::language_for(tab)).unwrap_or("plaintext");
        let root = tab
            .path
            .as_ref()
            .and_then(|path| self.scope.root(path))
            .map(Path::to_path_buf);
        let catalog = &mut self.suggest.catalog;
        if !force
            && catalog.loaded.as_ref().is_some_and(|(t, lang, r)| {
                t.elapsed() < Duration::from_secs(1) && lang == language && *r == root
            })
        {
            return;
        }
        let mut rows = vec![];
        if let Some(dir) = config_dir() {
            rows.extend(from_dir(&dir.join("snippets"), language, false));
        }
        if let Some(dir) = &root
            && self.workspace_trusted
        {
            rows.extend(from_dir(&dir.join(".vscode"), language, true));
        }
        if self.workspace_trusted && !crate::cli::config().disable_extensions {
            for extension in &self.extension_host.infos {
                if self.extension_installed.get(&extension.id) == Some(&false) {
                    continue;
                }
                let Ok(raw) = fs::read_to_string(extension.root.join("package.json")) else {
                    continue;
                };
                let Ok(package) = serde_json::from_str::<Value>(&raw) else {
                    continue;
                };
                let Some(snippets) = package
                    .pointer("/contributes/snippets")
                    .and_then(Value::as_array)
                else {
                    continue;
                };
                let Ok(dir) = extension.root.canonicalize() else {
                    continue;
                };
                for entry in snippets {
                    if entry["language"]
                        .as_str()
                        .is_some_and(|s| !s.is_empty() && s != language)
                    {
                        continue;
                    }
                    let Some(relative) = entry["path"].as_str() else {
                        continue;
                    };
                    let Ok(path) = dir.join(relative).canonicalize() else {
                        continue;
                    };
                    if !path.starts_with(&dir)
                        || !path
                            .metadata()
                            .is_ok_and(|m| m.is_file() && m.len() <= 2 * 1024 * 1024)
                    {
                        continue;
                    }
                    if let Ok(raw) = fs::read_to_string(path) {
                        rows.extend(definitions(&raw, language, &extension.id));
                    }
                }
            }
        }
        rows.sort_by(|a, b| {
            a.origin
                .cmp(&b.origin)
                .then(a.name.cmp(&b.name))
                .then(a.prefix.cmp(&b.prefix))
        });
        catalog.templates = rows;
        catalog.loaded = Some((Instant::now(), language.to_owned(), root));
    }

    pub(super) fn expand_template(&self, template: &str, start: usize, selected: &str) -> String {
        let tab = &self.tabs[self.active_tab];
        let path = tab.path.as_deref().unwrap_or_else(|| Path::new(&tab.title));
        let relative = self.scope.relative(path);
        let directory = path.parent().unwrap_or_else(|| Path::new(""));
        let line = tab
            .content
            .split('\n')
            .nth(tab.cursor_line)
            .unwrap_or_default();
        let word = word_at(&tab.content, tab.cursor_line, tab.cursor_col);
        let (tab_size, spaces) = self.indentation();
        let workspace = self.scope.root(path).unwrap_or(&self.workspace);
        let expanded = variables(
            template,
            &[
                (
                    "TM_FILENAME",
                    &path.file_name().unwrap_or_default().to_string_lossy(),
                ),
                (
                    "TM_FILENAME_BASE",
                    &path.file_stem().unwrap_or_default().to_string_lossy(),
                ),
                ("TM_FILEPATH", &path.to_string_lossy()),
                ("RELATIVE_FILEPATH", &relative.to_string_lossy()),
                ("TM_DIRECTORY", &directory.to_string_lossy()),
                (
                    "TM_DIRECTORY_BASE",
                    &directory.file_name().unwrap_or_default().to_string_lossy(),
                ),
                ("TM_CURRENT_LINE", line),
                ("TM_CURRENT_WORD", &word),
                ("TM_LINE_INDEX", &tab.cursor_line.to_string()),
                ("TM_LINE_NUMBER", &(tab.cursor_line + 1).to_string()),
                ("TM_SELECTED_TEXT", selected),
                ("SELECTION", selected),
                (
                    "WORKSPACE_NAME",
                    &workspace.file_name().unwrap_or_default().to_string_lossy(),
                ),
                ("WORKSPACE_FOLDER", &workspace.to_string_lossy()),
            ],
        );
        adjust_indentation(&expanded, &tab.content[..start], tab_size, spaces)
    }

    pub(in crate::app) fn insert_template(&mut self, template: &str, from_prefix: Option<&str>) {
        let Some(tab) = self
            .tabs
            .get(self.active_tab)
            .filter(|tab| tab.text_editable())
        else {
            return;
        };
        let (start, end) = if self.editor_selection_len > 0 && from_prefix.is_none() {
            let at = |i| {
                tab.content
                    .char_indices()
                    .nth(i)
                    .map_or(tab.content.len(), |(i, _)| i)
            };
            (
                at(self.editor_selection_start),
                at(self.editor_selection_end),
            )
        } else {
            let end = byte_index_at(&tab.content, tab.cursor_line, tab.cursor_col);
            let prefix = from_prefix.unwrap_or("");
            if !tab.content[..end].ends_with(prefix) {
                return;
            }
            (end - prefix.len(), end)
        };
        let selected = if from_prefix.is_none() {
            &tab.content[start..end]
        } else {
            ""
        };
        let mut item = Item::new("", "snippet");
        item.snippet = true;
        item.insert = Some(self.expand_template(template, start, selected));
        self.suggest.close();
        self.apply_item(&item, start..end, end, false);
    }

    pub(super) fn tab_completion(&mut self, ctx: &egui::Context) -> bool {
        if self.suggest.visible()
            || !self.snippet_tabstops.is_empty()
            || self.editor_selection_len > 0
            || !ctx.input(|i| i.key_pressed(Key::Tab))
            || !controls::key_modifiers(ctx).is_none()
            || self.str_setting("editor.tabCompletion", "off") == "off"
        {
            return false;
        }
        self.refresh_snippets(false);
        let tab = &self.tabs[self.active_tab];
        let at = byte_index_at(&tab.content, tab.cursor_line, tab.cursor_col);
        let before = &tab.content[..at];
        let matched = self
            .suggest
            .catalog
            .templates
            .iter()
            .filter(|s| !s.prefix.is_empty() && before.ends_with(&s.prefix))
            .max_by_key(|s| s.prefix.len());
        if let Some(t) = matched.cloned() {
            self.insert_template(&t.body, Some(&t.prefix));
            ctx.input_mut(|i| controls::take_plain_key(i, Key::Tab));
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jsonc_supports_aliases_scopes_and_multiline_bodies() {
        let raw = r#"{
            // Shared JavaScript/TypeScript snippets
            "Print": {"scope":"javascript, typescript","prefix":["log","print"],"body":["console.log($1);","$0"]},
            "Universal":{"body":"$TM_FILENAME"},
        }"#;
        let list = definitions(raw, "typescript", "user");
        assert_eq!(list.len(), 3);
        assert_eq!(list[1].body, "console.log($1);\n$0");
        assert_eq!(definitions(raw, "rust", "user")[0].name, "Universal");
    }
    #[test]
    fn inserted_variables_are_not_reinterpreted_as_snippet_text() {
        let text = variables(
            "$TM_FILENAME \u{24}{TM_FILENAME} $1 \\$TM_FILENAME",
            &[("TM_FILENAME", "a$1.rs")],
        );
        assert_eq!(text, r"a\$1.rs a\$1.rs $1 \$TM_FILENAME");
        assert_eq!(
            adjust_indentation("fn f() {\n\t$1\n}\n$0", "source\n  ", 3, true),
            "fn f() {\n     $1\n  }\n  $0"
        );
    }
}
