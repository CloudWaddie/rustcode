//! Normalize VS Code API calls and LSP WorkspaceEdit without losing the
//! boundaries between text snapshots or changing the order of file operations.
use super::*;
use base64::Engine;
use resources::{Operation, Options};

#[derive(Default)]
pub(super) struct Edit {
    pub changes: Vec<Change>,
    pub confirmations: Vec<String>,
}

pub(super) enum Change {
    Text {
        path: PathBuf,
        version: Option<Version>,
        edits: Vec<Value>,
        crlf: Option<bool>,
    },
    File(Operation),
}

pub(super) enum Version {
    Server(u64),
    Extension(u64),
}

fn document_path(value: &Value) -> Checked<PathBuf> {
    path_from_file_uri(value.as_str().ok_or(INVALID)?).ok_or(OUTSIDE)
}

fn extension_path(value: &Value) -> Checked<PathBuf> {
    let file = value.as_str().ok_or(INVALID)?;
    if file.starts_with("file:") {
        return document_path(value);
    }
    let path = PathBuf::from(file);
    if !path.is_absolute() && !file.starts_with("untitled:") {
        return Err(OUTSIDE);
    }
    Ok(path)
}

fn version(value: &Value) -> Checked<Option<u64>> {
    if value.is_null() {
        Ok(None)
    } else {
        value.as_u64().map(Some).ok_or(INVALID)
    }
}

fn option(value: &Value, key: &str) -> Checked<bool> {
    value
        .get(key)
        .map(|v| v.as_bool().ok_or(INVALID))
        .unwrap_or(Ok(false))
}

fn resource(item: &Value, extension: bool) -> Checked<Operation> {
    let options = &item["options"];
    let flags = Options {
        overwrite: option(options, "overwrite")?,
        ignore: option(options, "ignoreIfExists")?,
    };
    let path = |ext: &str, server: &str| {
        if extension {
            extension_path(&item[ext])
        } else {
            document_path(&item[server])
        }
    };
    match item["kind"].as_str() {
        Some("create") => {
            let bytes = match options.get("contents").filter(|_| extension) {
                None => Vec::new(),
                Some(data) => base64::engine::general_purpose::STANDARD
                    .decode(data.as_str().ok_or(INVALID)?)
                    .map_err(|_| INVALID)?,
            };
            Ok(Operation::Create {
                path: path("file", "uri")?,
                bytes: bytes.into(),
                flags,
            })
        }
        Some("rename") => Ok(Operation::Rename {
            from: path("file", "oldUri")?,
            to: path("target", "newUri")?,
            flags,
        }),
        Some("delete") => Ok(Operation::Delete {
            path: path("file", "uri")?,
            recursive: option(options, "recursive")?,
            ignore: option(options, "ignoreIfNotExists")?,
        }),
        _ => Err(INVALID),
    }
}

impl Edit {
    pub(super) fn text(
        &mut self,
        path: PathBuf,
        version: Option<Version>,
        edits: Vec<Value>,
        crlf: Option<bool>,
    ) {
        if !edits.is_empty() || crlf.is_some() {
            self.changes.push(Change::Text {
                path,
                version,
                edits,
                crlf,
            });
        }
    }
    fn metadata(&mut self, data: &Value) -> Checked<()> {
        if option(data, "needsConfirmation")? {
            let mut label = data["label"].as_str().ok_or(INVALID)?.to_owned();
            if let Some(desc) = data["description"].as_str().filter(|s| !s.is_empty()) {
                label.push('\n');
                label.push_str(desc);
            }
            if !self.confirmations.contains(&label) {
                self.confirmations.push(label);
            }
        }
        Ok(())
    }
    fn annotated(&mut self, value: &Value, item: &Value) -> Checked<()> {
        if let Some(key) = item.get("annotationId") {
            self.metadata(
                value["changeAnnotations"]
                    .get(key.as_str().ok_or(INVALID)?)
                    .ok_or(INVALID)?,
            )?;
        }
        Ok(())
    }
    pub(super) fn server(value: &Value) -> Checked<Self> {
        let mut plan = Self::default();
        if let Some(documents) = value.get("documentChanges") {
            for doc in documents.as_array().ok_or(INVALID)? {
                plan.annotated(value, doc)?;
                if doc.get("kind").is_some() {
                    plan.changes.push(Change::File(resource(doc, false)?));
                    continue;
                }
                let target = doc.get("textDocument").ok_or(INVALID)?;
                let path = document_path(&target["uri"])?;
                let version = version(&target["version"])?.map(Version::Server);
                let edits = doc["edits"].as_array().ok_or(INVALID)?;
                for edit in edits {
                    plan.annotated(value, edit)?;
                }
                plan.text(path, version, edits.clone(), None);
            }
        } else if let Some(changes) = value.get("changes") {
            for (uri, values) in changes.as_object().ok_or(INVALID)? {
                let path = path_from_file_uri(uri).ok_or(OUTSIDE)?;
                let edits = values.as_array().ok_or(INVALID)?;
                for edit in edits {
                    plan.annotated(value, edit)?;
                }
                plan.text(path, None, edits.clone(), None);
            }
        } else if !value.is_object() {
            return Err(INVALID);
        }
        Ok(plan)
    }
    pub(super) fn extension(value: &Value) -> Checked<Self> {
        let mut plan = Self::default();
        for entry in value["entries"].as_array().ok_or(INVALID)? {
            plan.metadata(&entry["metadata"])?;
            if entry.get("kind").is_some() {
                plan.changes.push(Change::File(resource(entry, true)?));
                continue;
            }
            let path = extension_path(&entry["file"])?;
            let version = version(&entry["version"])?.map(Version::Extension);
            for op in entry["operations"].as_array().ok_or(INVALID)? {
                plan.metadata(&op["metadata"])?;
            }
            plan.text(path, version, operations(entry)?, eol(entry)?);
        }
        Ok(plan)
    }
}

pub(super) fn eol(value: &Value) -> Checked<Option<bool>> {
    value["operations"]
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .rev()
        .find(|op| op["kind"] == "eol")
        .map(|op| match op["eol"].as_u64() {
            Some(1) => Ok(false),
            Some(2) => Ok(true),
            _ => Err(INVALID),
        })
        .transpose()
}
