//! Git's porcelain v2 format is a machine interface. With -z the second
//! path of a rename is a separate record, not a string containing an arrow.
use super::*;
use std::{ffi::OsString, path::Component, process::Command};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub(in crate::app) enum Group {
    Conflict,
    Index,
    Working,
    Untracked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct Entry {
    pub path: PathBuf,
    pub from: Option<PathBuf>,
    pub code: char,
    pub group: Group,
}

impl Entry {
    pub fn index(&self) -> bool {
        self.group == Group::Index
    }
    pub fn badge(&self) -> char {
        match self.code {
            '?' => 'U',
            'U' => '!',
            code => code,
        }
    }
    pub fn color(&self) -> Color32 {
        match self.code {
            '?' | 'A' | 'R' | 'C' => Color32::from_rgb(88, 166, 117),
            'D' | 'U' => Color32::from_rgb(235, 106, 94),
            _ => Color32::from_rgb(192, 151, 100),
        }
    }
    pub fn label(&self) -> &'static str {
        match self.code {
            '?' => "Untracked",
            'A' => "Added",
            'D' => "Deleted",
            'R' => "Renamed",
            'C' => "Copied",
            'U' => "Merge Conflict",
            'T' => "Type Changed",
            _ => "Modified",
        }
    }
}

#[derive(Default, Debug)]
pub(in crate::app) struct Repository {
    pub root: PathBuf,
    pub head: String,
    pub branch: String,
    pub upstream: String,
    pub ahead: usize,
    pub behind: usize,
    pub merge: Option<String>,
    pub entries: Vec<Entry>,
    pub graph: Vec<graph::Node>,
    pub by_path: HashMap<PathBuf, usize>,
}
impl Repository {
    pub fn on_branch(&self) -> String {
        if self.branch == "(detached)" {
            format!("{}…", self.head.chars().take(8).collect::<String>())
        } else {
            self.branch.clone()
        }
    }
    pub fn branch_label(&self) -> String {
        let mut s = self.on_branch();
        if self
            .entries
            .iter()
            .any(|e| matches!(e.group, Group::Working | Group::Untracked))
        {
            s.push('*');
        }
        if self.entries.iter().any(Entry::index) {
            s.push('+');
        }
        if self.entries.iter().any(|e| e.group == Group::Conflict) {
            s.push('!');
        }
        s
    }
    pub fn entry(&self, path: &Path) -> Option<&Entry> {
        self.by_path.get(path).and_then(|&i| self.entries.get(i))
    }
    pub fn staged(&self) -> bool {
        self.entries.iter().any(Entry::index)
    }
}

pub(super) fn command(root: &Path) -> Command {
    let mut cmd = crate::quiet_command("git");
    cmd.current_dir(root)
        .args(["--no-pager", "--literal-pathspecs", "-c", "color.ui=false"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .env("GIT_MERGE_AUTOEDIT", "no");
    cmd
}

pub(super) fn read(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = command(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

pub(super) fn path_bytes(data: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        PathBuf::from(OsString::from_vec(data.to_vec()))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(OsString::from(String::from_utf8_lossy(data).as_ref()))
    }
}

pub(super) fn file(root: &Path, data: &[u8]) -> Result<PathBuf, String> {
    let relative = path_bytes(data);
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err("Git returned a path outside the repository.".into());
    }
    Ok(root.join(relative))
}

fn header(repo: &mut Repository, row: &[u8]) {
    let Ok(text) = std::str::from_utf8(row) else {
        return;
    };
    let Some((name, value)) = text.trim_start_matches("# ").split_once(' ') else {
        return;
    };
    match name {
        "branch.oid" if value != "(initial)" => repo.head = value.into(),
        "branch.head" => repo.branch = value.into(),
        "branch.upstream" => repo.upstream = value.into(),
        "branch.ab" => {
            if let Some((plus, minus)) = value.split_once(' ') {
                repo.ahead = plus.trim_start_matches('+').parse().unwrap_or_default();
                repo.behind = minus.trim_start_matches('-').parse().unwrap_or_default();
            }
        }
        _ => {}
    }
}

fn parse(root: &Path, raw: &[u8], untracked: &str) -> Result<Repository, String> {
    let mut repo = Repository {
        root: root.into(),
        ..Default::default()
    };
    let mut records = raw.split(|&ch| ch == 0);
    while let Some(row) = records.next() {
        let Some(&kind) = row.first() else {
            continue;
        };
        let fields = match kind {
            b'#' => {
                header(&mut repo, row);
                continue;
            }
            b'1' => 9,
            b'2' => 10,
            b'u' => 11,
            b'?' => {
                if untracked != "hidden" {
                    let path = file(root, row.get(2..).ok_or("Invalid untracked path.")?)?;
                    let group = if untracked == "separate" {
                        Group::Untracked
                    } else {
                        Group::Working
                    };
                    repo.entries.push(Entry {
                        path,
                        from: None,
                        code: '?',
                        group,
                    });
                }
                continue;
            }
            _ => continue,
        };
        let mut parts = row.splitn(fields, |&ch| ch == b' ');
        let pair = parts
            .nth(1)
            .filter(|s| s.len() == 2)
            .ok_or("Invalid Git status.")?;
        let path = file(root, parts.nth(fields - 3).ok_or("Missing file path.")?)?;
        let from = if kind == b'2' {
            Some(file(root, records.next().ok_or("Missing original path.")?)?)
        } else {
            None
        };
        if kind == b'u' {
            repo.entries.push(Entry {
                path,
                from,
                code: 'U',
                group: Group::Conflict,
            });
            continue;
        }
        for (group, &letter) in [Group::Index, Group::Working].into_iter().zip(pair) {
            if letter == b'.' || letter == b' ' {
                continue;
            }
            let original = if matches!(letter, b'R' | b'C') {
                from.clone()
            } else {
                None
            };
            repo.entries.push(Entry {
                path: path.clone(),
                from: original,
                code: letter as char,
                group,
            });
        }
    }
    // Keep path order within the section, including untracked files. A
    // partially staged path is independently actionable in both sections.
    repo.entries
        .sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.path.cmp(&b.path)));
    repo.by_path = repo
        .entries
        .iter()
        .enumerate()
        .map(|(i, e)| (e.path.clone(), i))
        .collect();
    Ok(repo)
}

pub(super) fn inspect(root: &Path, untracked: &str) -> Result<Repository, String> {
    let raw = read(
        root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
            "--renames",
        ],
    )?;
    let mut repo = parse(root, &raw, untracked)?;
    if let Ok(git_dir) = read(root, &["rev-parse", "--absolute-git-dir"]) {
        let data = git_dir.strip_suffix(b"\n").unwrap_or(&git_dir);
        let dir = path_bytes(data.strip_suffix(b"\r").unwrap_or(data));
        if dir.join("MERGE_HEAD").is_file() {
            repo.merge = Some(
                fs::read_to_string(dir.join("MERGE_MSG"))
                    .unwrap_or_default()
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .into(),
            );
        }
    }
    Ok(repo)
}

/// Only scan the trusted workspace roots and their requested children.
/// Never discover an unrelated parent repository from a loose file.
pub(super) fn roots(folders: &[PathBuf], depth: usize) -> Vec<PathBuf> {
    let mut pending = folders
        .iter()
        .cloned()
        .map(|p| (p, 0usize))
        .collect::<Vec<_>>();
    let mut repos = Vec::new();
    let mut visited = HashSet::new();
    while let Some((dir, level)) = pending.pop() {
        if !visited.insert(dir.clone()) || visited.len() > 4096 {
            continue;
        }
        if dir.join(".git").exists() {
            repos.push(dir.clone());
        }
        if level == depth {
            continue;
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let name = entry.file_name();
                if matches!(
                    name.to_str(),
                    Some(
                        ".git"
                            | "node_modules"
                            | "target"
                            | "vendor"
                            | ".venv"
                            | ".cache"
                            | ".hg"
                            | ".svn"
                            | "dist"
                            | "build"
                    )
                ) {
                    continue;
                }
                if level + 1 == depth && !entry.path().join(".git").exists() {
                    continue;
                }
                pending.push((entry.path(), level + 1));
            }
        }
    }
    repos.sort_by_cached_key(|p| (folders.iter().position(|f| p.starts_with(f)), p.clone()));
    repos
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v2_records_preserve_both_changes_and_literal_paths() {
        let bytes=b"# branch.oid abc\0# branch.head topic\0# branch.ab +4 -3\0# branch.upstream origin/topic\0\
        1 MM N... 1 2 3 a b file name\0\
        2 R. N... 1 2 3 a b R100 new -> name\0old name\0\
        ? \xe6\x97\xa5.txt\0\
        u UU N... 1 2 3 4 5 6 7 conflict file\0";
        let root = Path::new("working");
        let repo = parse(root, bytes, "mixed").unwrap();
        assert_eq!(repo.entries.len(), 5);
        assert_eq!(repo.branch_label(), "topic*+!");
        assert_eq!((repo.ahead, repo.behind), (4, 3));
        assert_eq!(
            repo.entry(&root.join("file name")).unwrap().group,
            Group::Working
        );
        let renamed = repo.entry(&root.join("new -> name")).unwrap();
        assert_eq!(renamed.from, Some(root.join("old name")));
        assert_eq!(repo.entry(&root.join("日.txt")).unwrap().badge(), 'U');
        assert_eq!(repo.entries[0].group, Group::Conflict);
        assert_eq!(parse(root, bytes, "hidden").unwrap().entries.len(), 4);
        assert_eq!(
            parse(root, bytes, "separate").unwrap().entries[4].group,
            Group::Untracked
        );
    }

    #[cfg(unix)]
    #[test]
    fn no_lossy_decoding_for_invalid_unicode_newlines_or_quotes() {
        use std::os::unix::ffi::OsStrExt;
        let repo = parse(Path::new("p"), b"? line\nwith\"\x80 \0", "mixed").unwrap();
        assert_eq!(
            repo.entries[0].path.as_os_str().as_bytes(),
            b"p/line\nwith\"\x80 "
        );
    }

    #[test]
    fn reject_parent_paths_or_incomplete_rename_pairs() {
        let root = Path::new("root");
        assert!(parse(root, b"? ../secret\0", "mixed").is_err());
        assert!(parse(root, b"2 R. N... 1 2 3 a b R100 new name\0", "mixed").is_err());
        assert!(parse(root, b"1 M. N...\0", "mixed").is_err());
    }
    #[test]
    fn discovery_is_scoped_and_deduplicates_explicit_child_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let sub = base.join("sub");
        fs::create_dir_all(sub.join(".git")).unwrap();
        fs::create_dir_all(base.join("target/dep/.git")).unwrap();
        fs::create_dir_all(base.join("other/nested/.git")).unwrap();
        assert_eq!(roots(&[base.into(), sub.clone()], 1), [sub.clone()]);
        assert_eq!(roots(&[sub.join("src")], 1), Vec::<PathBuf>::new());
        assert_eq!(roots(&[base.into()], 2).len(), 2);
    }
}
