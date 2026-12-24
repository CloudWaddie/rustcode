//! Language, indentation and encoding choices from the editor status bar.
use super::*;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum DocumentPicker {
    #[default]
    Language,
    Associate,
    Indent,
    TabSize(Option<bool>),
    Eol,
    Encoding,
    SaveWith,
    ReopenWith,
    Snippets,
    ImageZoom,
    FrontMatter,
    ReopenEditor,
}
use DocumentPicker::*;

#[derive(Clone, Debug)]
pub(super) enum Action {
    Open(DocumentPicker),
    Zoom(u32),
    FrontMatter(&'static str),
    Editor(bool),
    SetTabSize(usize, bool),
    Eol(bool),
    DetectIndent,
    Convert(bool),
    Trim,
    Encoding(FileEncoding, bool),
    DetectLanguage,
    Language(String, String),
    ConfigureLanguage,
    SearchExtensions,
    InsertSnippet(String),
}

impl DocumentPicker {
    pub(super) fn hint(self) -> &'static str {
        match self {
            ImageZoom => "Select zoom level",
            FrontMatter => "Select how to show front matter in Markdown previews",
            ReopenEditor => "Select editor for this file",
            Language => "Select Language Mode",
            Snippets => "Select a snippet",
            Associate => "Select Language Mode to Associate with This File Type",
            Indent | Encoding => "Select Action",
            TabSize(_) => "Select Tab Size for Current File",
            Eol => "Select End of Line Sequence",
            ReopenWith => "Select File Encoding to Reopen File",
            SaveWith => "Select File Encoding to Save with",
        }
    }
}

pub(in crate::app) fn extension(id: &str) -> &str {
    match id {
        "rust" => "rs",
        "javascript" => "js",
        "typescript" => "ts",
        "javascriptreact" => "jsx",
        "typescriptreact" => "tsx",
        "shellscript" => "sh",
        "python" => "py",
        "ruby" => "rb",
        "csharp" => "cs",
        "markdown" => "md",
        "plaintext" => "txt",
        "powershell" => "ps1",
        "kotlin" => "kt",
        other => other,
    }
}

pub(in crate::app) fn language_label(id: &str) -> Option<String> {
    LANGUAGES
        .iter()
        .find(|(_, key)| *key == id)
        .map(|&(name, _)| name.to_owned())
        .or_else(|| crate::textmate::label(id))
}

pub(in crate::app) fn language_id(name: &str) -> Option<String> {
    LANGUAGES
        .iter()
        .find(|(label, _)| *label == name)
        .map(|&(_, id)| id.to_owned())
        .or_else(|| crate::textmate::language_id(name))
}

impl VSCodeClone {
    pub(in crate::app) fn show_document_picker(&mut self, mode: DocumentPicker) {
        if self.tabs.get(self.active_tab).is_none_or(|t| {
            t.welcome
                || t.extension_ui.is_some()
                || t.keybindings_ui
                || t.settings_ui
                || (t.image.is_some() && !matches!(mode, ImageZoom | ReopenEditor))
                || t.diff_original.is_some()
        }) {
            self.notify("Open a text document first.");
            return;
        }
        if mode == Snippets {
            self.refresh_snippets(true);
        }
        self.show_picker("");
        self.picker.mode = Mode::Document(mode);
    }
    pub(in crate::app) fn detect_document_indentation(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab).filter(|t| t.editable()) {
            tab.detected_indent = indentation::detect(&tab.content);
            tab.indent_override = Some(
                tab.detected_indent
                    .resolve((self.tab_size, self.insert_spaces)),
            );
        }
    }
    pub(super) fn document_choices(&self, mode: DocumentPicker, q: &str) -> Vec<Item> {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return vec![];
        };
        let query = q.trim();
        let mut out = vec![];
        let mut row = |name: &str, detail: &str, group: &str, action: Action, active: bool| {
            let matches = if matches!(
                action,
                Action::ConfigureLanguage | Action::SearchExtensions | Action::Open(Associate)
            ) {
                name.to_lowercase().contains(&query.to_lowercase())
            } else {
                fuzzy_score(query, &format!("{name} {detail}")).is_some()
            };
            if matches {
                let mut item = Item::new(name, Target::Document(action));
                item.rank = usize::from(active && query.is_empty());
                item.detail = detail.into();
                if query.is_empty() {
                    item.group = group.into();
                }
                out.push(item);
            }
        };
        match mode {
            FrontMatter => {
                let current = self.str_setting("markdown.preview.frontMatter", "table");
                for (key, label) in [
                    ("table", "Table"),
                    ("codeBlock", "Code Block"),
                    ("hide", "Hide"),
                ] {
                    row(
                        label,
                        if current == key { "Current" } else { "" },
                        "",
                        Action::FrontMatter(key),
                        current == key,
                    );
                }
            }
            ImageZoom => {
                for level in [1000, 500, 200, 100, 50, 20, 0] {
                    let label = if level == 0 {
                        "Whole Image".to_owned()
                    } else {
                        format!("{level}%")
                    };
                    row(&label, "", "", Action::Zoom(level), false);
                }
            }
            ReopenEditor => {
                let image = tab.can_show_image();
                let notebook = tab.has_notebook_path();
                let markdown = VSCodeClone::syntax_extension_for(tab) == "md";
                let preview = tab.image.is_some()
                    || tab.markdown_mode != tabs::MarkdownMode::Source
                    || tab.notebook_editor();
                for choose in [false, true] {
                    if choose && !image && !markdown && !notebook {
                        continue;
                    }
                    let name = match (choose, image) {
                        (false, _) => "Text Editor",
                        (true, _) if notebook => "Jupyter Notebook",
                        (true, true) => "Image Preview",
                        (true, false) => "Markdown Preview",
                    };
                    let detail = match (choose == preview, choose == (image || notebook)) {
                        (true, true) => "Active and Default",
                        (true, false) => "Active",
                        (false, true) => "Default",
                        _ => "",
                    };
                    row(name, detail, "", Action::Editor(choose), false);
                }
            }
            Snippets => {
                let mut previous = "";
                for (name, description, origin, body, prefix) in self.suggest.snippet_rows() {
                    let detail = if prefix.is_empty() {
                        description.to_owned()
                    } else {
                        format!("{prefix}  {description}")
                    };
                    row(
                        name,
                        &detail,
                        if previous == origin { "" } else { origin },
                        Action::InsertSnippet(body.to_owned()),
                        false,
                    );
                    previous = origin;
                }
                if out.is_empty() {
                    out.push(Item::message("No snippets available."));
                }
            }
            Eol => {
                row("LF", "", "", Action::Eol(false), !tab.crlf);
                row("CRLF", "", "", Action::Eol(true), tab.crlf);
            }
            Indent => {
                row(
                    "Indent Using Spaces",
                    "",
                    "change view",
                    Action::Open(TabSize(Some(true))),
                    false,
                );
                row(
                    "Indent Using Tabs",
                    "",
                    "",
                    Action::Open(TabSize(Some(false))),
                    false,
                );
                row(
                    "Change Tab Display Size",
                    "",
                    "",
                    Action::Open(TabSize(None)),
                    false,
                );
                row(
                    "Detect Indentation from Content",
                    "",
                    "convert file",
                    Action::DetectIndent,
                    false,
                );
                row(
                    "Convert Indentation to Spaces",
                    "",
                    "",
                    Action::Convert(true),
                    false,
                );
                row(
                    "Convert Indentation to Tabs",
                    "",
                    "",
                    Action::Convert(false),
                    false,
                );
                row("Trim Trailing Whitespace", "", "", Action::Trim, false);
            }
            TabSize(style) => {
                let (current, spaces) = self.indentation();
                for n in 1..=16 {
                    let detail = if n == self.tab_size {
                        "Configured Tab Size"
                    } else if n == current {
                        "Current Tab Size"
                    } else {
                        ""
                    };
                    row(
                        &n.to_string(),
                        detail,
                        "",
                        Action::SetTabSize(n, style.unwrap_or(spaces)),
                        n == current,
                    );
                }
            }
            Encoding => {
                if tab.path.is_some() {
                    row(
                        "Reopen with Encoding",
                        "",
                        "",
                        Action::Open(ReopenWith),
                        false,
                    );
                }
                if tab.editable() {
                    row("Save with Encoding", "", "", Action::Open(SaveWith), false);
                }
            }
            SaveWith | ReopenWith => {
                for &(label, key, codec) in encoding::ENCODINGS {
                    if mode == ReopenWith && codec == FileEncoding::Utf8Bom {
                        continue;
                    }
                    row(
                        label,
                        key,
                        "",
                        Action::Encoding(codec, mode == ReopenWith),
                        codec == tab.encoding,
                    );
                }
            }
            Language | Associate => {
                let current = Self::language_for(tab);
                if mode == Language {
                    row("Auto Detect", "", "", Action::DetectLanguage, false);
                    let ext = tab
                        .path
                        .as_ref()
                        .and_then(|p| p.extension())
                        .map(|ext| format!(".{}", ext.to_string_lossy()));
                    if let Some(ext) = &ext {
                        row(
                            &format!("Configure File Association for '{ext}'..."),
                            "",
                            "",
                            Action::Open(Associate),
                            false,
                        );
                    }
                    row(
                        &format!("Configure '{current}' language based settings..."),
                        "",
                        "",
                        Action::ConfigureLanguage,
                        false,
                    );
                    if let Some(ext) = ext {
                        row(
                            &format!("Search Marketplace Extensions for '{ext}'..."),
                            "",
                            "",
                            Action::SearchExtensions,
                            false,
                        );
                    }
                }
                let additions = crate::textmate::languages();
                let mut languages = LANGUAGES.to_vec();
                for (name, id) in &additions {
                    if !languages.iter().any(|(_, key)| *key == id) {
                        languages.push((name, id));
                    }
                }
                languages.sort_by_cached_key(|(name, _)| name.to_lowercase());
                for (i, &(name, id)) in languages.iter().enumerate() {
                    let extra = if name == current {
                        " - Current Language"
                    } else {
                        ""
                    };
                    row(
                        name,
                        &format!("({id}){extra}"),
                        if i == 0 { "languages (identifier)" } else { "" },
                        Action::Language(name.into(), id.into()),
                        false,
                    );
                }
            }
        }
        if !query.is_empty() {
            out.sort_by_key(|i| {
                command_score(&query.to_lowercase(), &i.label).unwrap_or(usize::MAX)
            });
        }
        out
    }
    pub(in crate::app) fn reopen_editor(&mut self, preview: bool) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        if tab.has_notebook_path() {
            tab.notebook_source = !preview;
            self.editor_focus_request = true;
            self.editor_cursor_restore = true;
        } else if tab.can_show_image() {
            self.image_mode(preview);
        } else if preview != (tab.markdown_mode != tabs::MarkdownMode::Source) {
            self.toggle_markdown_preview(false);
        }
    }
    pub(super) fn apply_choice(&mut self, action: Action, mode: Mode) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        match action {
            Action::FrontMatter(choice) => {
                if let Err(error) = self.update_setting(
                    false,
                    None,
                    "markdown.preview.frontMatter",
                    Some(serde_json::json!(choice)),
                ) {
                    self.notify(error);
                }
            }
            Action::Zoom(level) => self.image_zoom(level),
            Action::Editor(preview) => self.reopen_editor(preview),
            Action::InsertSnippet(body) => self.insert_template(&body, None),
            Action::Open(next) => self.show_document_picker(next),
            Action::SetTabSize(n, spaces) => tab.indent_override = Some((n, spaces)),
            Action::Eol(crlf) => {
                if tab.editable() {
                    tab.crlf = crlf;
                    if tab.dirty() {
                        tab.preview = false;
                    }
                }
            }
            Action::DetectIndent => self.detect_document_indentation(),
            Action::Convert(spaces) => self.convert_indentation(spaces),
            Action::Trim => self.trim_trailing_whitespace(),
            Action::Encoding(codec, true) => {
                if let Err(err) = tab.reopen_with(codec) {
                    self.notify(err);
                } else {
                    self.editor_focus_request = true;
                }
            }
            Action::Encoding(codec, false) => {
                if tab.editable() {
                    if let Err(e) = encode_file_text(&tab.content, tab.crlf, codec) {
                        self.notify(e.to_string());
                    } else {
                        tab.encoding = codec;
                        self.save_active();
                    }
                }
            }
            Action::DetectLanguage => {
                tab.language_override = None;
                let first = tab.content.lines().next().unwrap_or_default();
                if Self::language_for(tab) == "Plain Text" && first.starts_with("#!") {
                    tab.language_override = [
                        ("python", "Python"),
                        ("node", "JavaScript"),
                        ("ruby", "Ruby"),
                        ("sh", "Shell Script"),
                        ("perl", "Perl"),
                    ]
                    .iter()
                    .find(|(key, _)| first.contains(key))
                    .map(|(_, name)| name.to_string());
                }
            }
            Action::Language(label, id) => {
                if mode == Mode::Document(Associate) {
                    let Some(ext) = tab
                        .path
                        .as_ref()
                        .and_then(|p| p.extension())
                        .map(|s| s.to_string_lossy().into_owned())
                    else {
                        return;
                    };
                    if let Err(err) = self.associate_language(&ext, &id) {
                        self.notify(err);
                        return;
                    }
                }
                self.tabs[self.active_tab].language_override = Some(label);
                self.activate_language_ids(&[&id]);
            }
            Action::ConfigureLanguage => {
                let lang = Self::language_for(tab);
                let id = language_id(&lang).unwrap_or_else(|| "plaintext".to_owned());
                if let Err(err) = self.configure_language(&id) {
                    self.notify(err);
                }
            }
            Action::SearchExtensions => {
                if let Some(ext) = tab.path.as_ref().and_then(|p| p.extension()) {
                    self.extensions_query = format!("@ext:{}", ext.to_string_lossy());
                    self.sidebar_visible = true;
                    self.activity = Activity::Extensions;
                }
            }
        }
    }
}
const LANGUAGES: &[(&str, &str)] = &[
    ("Agent", "chatagent"),
    ("Batch", "bat"),
    ("BibTeX", "bibtex"),
    ("Binary", "code-text-binary"),
    ("C", "c"),
    ("C#", "csharp"),
    ("C++", "cpp"),
    ("Clojure", "clojure"),
    ("Code Snippets", "snippets"),
    ("CoffeeScript", "coffeescript"),
    ("Compose", "dockercompose"),
    ("CSS", "css"),
    ("CUDA C++", "cuda-cpp"),
    ("Dart", "dart"),
    ("Diff", "diff"),
    ("Dockerfile", "dockerfile"),
    ("F#", "fsharp"),
    ("Go", "go"),
    ("Groovy", "groovy"),
    ("Handlebars", "handlebars"),
    ("HTML", "html"),
    ("Ini", "ini"),
    ("Java", "java"),
    ("JavaScript", "javascript"),
    ("JavaScript React", "javascriptreact"),
    ("JSON", "json"),
    ("JSON with Comments", "jsonc"),
    ("Julia", "julia"),
    ("Kotlin", "kotlin"),
    ("Less", "less"),
    ("Lua", "lua"),
    ("Makefile", "makefile"),
    ("Markdown", "markdown"),
    ("Objective-C", "objective-c"),
    ("Perl", "perl"),
    ("PHP", "php"),
    ("Plain Text", "plaintext"),
    ("PowerShell", "powershell"),
    ("Python", "python"),
    ("R", "r"),
    ("Ruby", "ruby"),
    ("Rust", "rust"),
    ("SCSS", "scss"),
    ("Shell Script", "shellscript"),
    ("SQL", "sql"),
    ("Swift", "swift"),
    ("TOML", "toml"),
    ("TypeScript", "typescript"),
    ("TypeScript React", "typescriptreact"),
    ("XML", "xml"),
    ("YAML", "yaml"),
];
