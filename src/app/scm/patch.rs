//! Stage a block of a Git comparison without writing the working file.
//! Check the blob shown to the user before applying an index-only patch.
use super::*;
use std::{io::Write, process::Stdio};

#[derive(Clone, Debug)]
pub(super) struct Patch {
    pub stage: bool,
    file: PathBuf,
    index: Arc<str>,
    replacement: Arc<str>,
}

fn quote(path: &Path) -> Result<String, String> {
    #[cfg(unix)]
    use std::os::unix::ffi::OsStrExt;
    #[cfg(unix)]
    let bytes = path.as_os_str().as_bytes();
    #[cfg(not(unix))]
    let normalized = path
        .to_str()
        .ok_or("The path cannot be represented as text.")?
        .replace('\\', "/");
    #[cfg(not(unix))]
    let bytes = normalized.as_bytes();
    let mut name = String::new();
    for byte in bytes {
        match byte {
            b' '..=b'~' if !matches!(byte, b'"' | b'\\') => name.push(*byte as char),
            _ => name.push_str(&format!("\\{byte:03o}")),
        }
    }
    Ok(name)
}

fn append(patch: &mut String, marker: char, line: &str) {
    patch.push(marker);
    patch.push_str(line);
    if !line.ends_with('\n') {
        patch.push_str("\n\\ No newline at end of file\n");
    }
}

fn unified(file: &Path, before: &str, after: &str) -> Result<String, String> {
    let name = quote(file)?;
    let old = before.split_inclusive('\n').collect::<Vec<_>>();
    let new = after.split_inclusive('\n').collect::<Vec<_>>();
    let common = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[common..]
        .iter()
        .rev()
        .zip(new[common..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let span = |n: usize| format!("{},{}", usize::from(n != 0), n);
    // Full context means a nearby change cannot shift this block onto
    // another copy of the same text if the index is updated concurrently.
    let mut patch = format!(
        "diff --git \"a/{name}\" \"b/{name}\"\n--- \"a/{name}\"\n+++ \"b/{name}\"\n@@ -{} +{} @@\n",
        span(old.len()),
        span(new.len())
    );
    for line in &old[..common] {
        append(&mut patch, ' ', line);
    }
    for line in &old[common..old.len() - tail] {
        append(&mut patch, '-', line);
    }
    for line in &new[common..new.len() - tail] {
        append(&mut patch, '+', line);
    }
    for line in &old[old.len() - tail..] {
        append(&mut patch, ' ', line);
    }
    Ok(patch)
}

impl Patch {
    pub(super) fn apply(&self, root: &Path) -> Result<String, String> {
        let path = operations::relative(root, &self.file)?;
        let mut object = std::ffi::OsString::from(":");
        #[cfg(windows)]
        object.push(path.to_string_lossy().replace('\\', "/"));
        #[cfg(not(windows))]
        object.push(path);
        let result = repository::command(root)
            .args(["cat-file", "blob"])
            .arg(object)
            .output()
            .map_err(|e| e.to_string())?;
        if !result.status.success() {
            return Err("The index changed. Reopen the comparison.".into());
        }
        let original = std::str::from_utf8(&result.stdout)
            .map_err(|_| "Staging individual blocks requires a UTF-8 Git blob.")?;
        let bom = original.strip_prefix('\u{feff}');
        let normalized = bom.unwrap_or(original).replace("\r\n", "\n");
        if self.index.as_ref() != normalized {
            return Err("The index changed. Reopen the comparison.".into());
        }
        if self.index == self.replacement {
            return Ok(String::new());
        }
        let mut text = self.replacement.to_string();
        if original.contains("\r\n") {
            if normalized.matches('\n').count() != original.matches("\r\n").count() {
                return Err("Stage the whole file to preserve mixed line endings.".into());
            }
            text = text.replace('\n', "\r\n");
        }
        if bom.is_some() {
            text.insert(0, '\u{feff}');
        }
        let patch = unified(path, original, &text)?;
        let mut child = repository::command(root)
            .args([
                "apply",
                "--cached",
                "--whitespace=nowarn",
                "--unidiff-zero",
                "-",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let written = child
            .stdin
            .take()
            .ok_or("Could not open Git input.")?
            .write_all(patch.as_bytes());
        let result = operations::completion(child.wait_with_output().map_err(|e| e.to_string())?)?;
        written.map_err(|e| e.to_string())?;
        Ok(result)
    }
}

impl VSCodeClone {
    pub(in crate::app) fn git_patch(
        &mut self,
        file: PathBuf,
        stage: bool,
        index: Arc<str>,
        replacement: String,
    ) {
        let Some(root) = self.scm.for_file(&file).map(|r| r.root.clone()) else {
            self.notify("Open a Git repository before staging a change.");
            return;
        };
        self.queue_git(
            &root,
            Job::Patch(Patch {
                stage,
                file,
                index,
                replacement: replacement.into(),
            }),
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn patch_only_updates_index_with_literal_paths_and_line_endings() {
        if crate::quiet_command("git")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        operations::execute(root, &Job::Init).unwrap();
        repository::read(root, &["config", "core.autocrlf", "false"]).unwrap();
        for (n, (left, right)) in [
            ("alpha\nbeta\nomega\n", "alpha\nnew\nomega\n"),
            ("", "empty to one"),
            ("original", ""),
            ("π\n", "π"),
            ("π", "π\n"),
            ("same\nsame\nsame\n", "same\nnew\nsame\n"),
            ("a\r\nb\r\nc\r\n", "a\r\n新\r\nc\r\n"),
            ("\u{feff}a\r\nb", "\u{feff}a\r\nend"),
        ]
        .into_iter()
        .enumerate()
        {
            let name = format!("test π [{n}].txt");
            let file = root.join(&name);
            fs::write(&file, left).unwrap();
            repository::read(root, &["add", "--", &name]).unwrap();
            fs::write(&file, "independent working tree").unwrap();
            let normalized = |s: &str| -> Arc<str> {
                s.trim_start_matches('\u{feff}')
                    .replace("\r\n", "\n")
                    .into()
            };
            let patch = Patch {
                file: file.clone(),
                stage: true,
                index: normalized(left),
                replacement: normalized(right),
            };
            patch
                .apply(root)
                .unwrap_or_else(|err| panic!("case {n}: {err}"));
            let read = || repository::read(root, &["show", &format!(":{name}")]).unwrap();
            assert_eq!(read(), right.as_bytes());
            assert!(patch.apply(root).is_err(), "stale comparison {n}");
            Patch {
                file: file.clone(),
                stage: false,
                index: normalized(right),
                replacement: normalized(left),
            }
            .apply(root)
            .unwrap();
            assert_eq!(read(), left.as_bytes());
            assert_eq!(
                fs::read_to_string(&file).unwrap(),
                "independent working tree"
            );
        }
    }
}
