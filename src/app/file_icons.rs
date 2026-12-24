//! Render Code file icon themes in a shared cache for the workbench.
use super::*;
use crate::extensions::Local;
use serde_json::{Map, Value};
mod associations;
mod catalog;
mod fonts;
mod paint;
mod product;

use associations::Associations;
use catalog::{Choice, Source};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    File,
    Product,
}

impl Kind {
    pub fn setting(self) -> &'static str {
        match self {
            Self::File => "workbench.iconTheme",
            Self::Product => "workbench.productIconTheme",
        }
    }
    fn default_id(self) -> &'static str {
        match self {
            Self::File => "vs-seti",
            Self::Product => "Default",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::File => "File Icon Theme",
            Self::Product => "Product Icon Theme",
        }
    }
    pub fn query(self) -> &'static str {
        match self {
            Self::File => "@category:Themes @tag:icon-theme ",
            Self::Product => "@category:Themes @tag:product-icon-theme ",
        }
    }
}

struct Active {
    choice: Choice,
    doc: Value,
    cache: paint::Cache,
    files: bool,
    folders: bool,
}
impl Active {
    fn read(choice: &Choice) -> Option<Self> {
        let doc = choice.source.document()?;
        if !matches!(choice.source, Source::Disabled) && !doc["iconDefinitions"].is_object() {
            return None;
        }
        let files = ["file", "fileNames", "fileExtensions", "languageIds"]
            .iter()
            .any(|k| doc.get(k).is_some());
        let folders = ["folder", "folderNames", "folderExpanded", "rootFolder"]
            .iter()
            .any(|k| doc.get(k).is_some());
        Some(Self {
            choice: choice.clone(),
            doc,
            cache: Default::default(),
            files,
            folders,
        })
    }
    fn associations(&self) -> Associations<'_> {
        Associations::new(&self.doc, theme_kind())
    }
}
#[derive(Default)]
pub(super) struct State {
    revision: Option<u64>,
    choices: Vec<Choice>,
    files: Option<Active>,
    product: product::Product,
    preferences: HashMap<Kind, String>,
    preview: Option<Kind>,
}
impl State {
    pub fn configure<'a>(
        &mut self,
        packages: impl Iterator<Item = &'a Local>,
        revision: u64,
        user: &Map<String, Value>,
        workspace: &Map<String, Value>,
    ) {
        if self.revision != Some(revision) {
            self.revision = Some(revision);
            self.choices = catalog::list(packages);
            self.files = None;
            self.product.invalidate();
        }
        for kind in [Kind::File, Kind::Product] {
            let setting = kind.setting();
            let id = match workspace.get(setting).or_else(|| user.get(setting)) {
                Some(Value::Null) if kind == Kind::File => "none",
                Some(Value::String(id)) => id,
                _ => kind.default_id(),
            };
            self.preferences.insert(kind, id.into());
            if self.preview != Some(kind) {
                self.select(kind, id);
            }
        }
    }
    pub fn choices(&self, kind: Kind) -> impl Iterator<Item = &Choice> {
        self.choices.iter().filter(move |c| c.kind == kind)
    }
    pub fn selected(&self, kind: Kind) -> &str {
        match kind {
            Kind::File => self
                .files
                .as_ref()
                .map(|f| f.choice.id.as_str())
                .unwrap_or(kind.default_id()),
            Kind::Product => self.product.id(),
        }
    }
    fn select(&mut self, kind: Kind, id: &str) -> bool {
        let choice = self
            .choices(kind)
            .find(|c| c.id.eq_ignore_ascii_case(id) || c.label.eq_ignore_ascii_case(id))
            .cloned();
        let Some(choice) = choice else {
            if id != kind.default_id() {
                self.select(kind, kind.default_id());
            }
            return false;
        };
        match kind {
            Kind::File => {
                if self
                    .files
                    .as_ref()
                    .is_some_and(|f| f.choice.id == choice.id)
                {
                    return true;
                }
                let Some(active) = Active::read(&choice) else {
                    if id != kind.default_id() {
                        self.select(kind, kind.default_id());
                    }
                    return false;
                };
                self.files = Some(active);
                true
            }
            Kind::Product => self.product.select(&choice),
        }
    }
    pub fn preview(&mut self, kind: Kind, id: &str) -> bool {
        self.preview = Some(kind);
        self.select(kind, id)
    }
    pub fn restore(&mut self) {
        if let Some(kind) = self.preview.take() {
            let id = self
                .preferences
                .get(&kind)
                .cloned()
                .unwrap_or_else(|| kind.default_id().into());
            self.select(kind, &id);
        }
    }
    pub fn sync(&mut self, ctx: &egui::Context) {
        self.product.sync(ctx)
    }
    pub fn enabled(&self) -> bool {
        self.files.as_ref().is_some_and(|f| f.files)
    }
    pub fn folders(&self) -> bool {
        self.files.as_ref().is_some_and(|f| f.folders)
    }
    pub fn arrows(&self) -> bool {
        !self.folders()
            || self
                .files
                .as_ref()
                .is_none_or(|f| f.doc["hidesExplorerArrows"] != true)
    }
    pub fn paint_language(
        &self,
        p: &egui::Painter,
        pos: Pos2,
        path: &Path,
        language: Option<&str>,
        points: f32,
    ) {
        let Some(f) = &self.files else { return };
        if !f.files {
            return;
        }
        if let Some(id) = f.associations().file(path, language)
            && f.cache.paint(p, pos, f, id, points)
        {
            return;
        }
        p.text(
            pos,
            Align2::CENTER_CENTER,
            icons::FILE.to_string(),
            font(15.),
            FG_DIM(),
        );
    }
    pub fn paint(&self, p: &egui::Painter, pos: Pos2, path: impl AsRef<Path>, points: f32) {
        self.paint_language(p, pos, path.as_ref(), None, points)
    }
    pub fn folder(
        &self,
        p: &egui::Painter,
        pos: Pos2,
        path: &Path,
        expanded: bool,
        root: bool,
    ) -> bool {
        let Some(f) = &self.files else { return false };
        if let Some(id) = f.associations().folder(path, expanded, root) {
            f.cache.paint(p, pos, f, id, 18.)
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests;
