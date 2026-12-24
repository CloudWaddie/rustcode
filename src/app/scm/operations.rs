use super::*;
use repository::command;
use std::process::{Command, Output};

#[derive(Clone, Debug)]
pub(super) enum Job {
    Init,
    Rebase(String),
    RebaseAbort,
    RebaseContinue,
    Merge(String),
    CherryPick(String),
    Submodules,
    Stage(Vec<Entry>),
    Patch(patch::Patch),
    Unstage(Vec<Entry>),
    Discard(Entry),
    DiscardAll(Vec<Entry>),
    Commit {
        message: String,
        all: bool,
        amend: bool,
        after: Option<After>,
    },
    Fetch,
    Pull,
    Push,
    Sync,
    Publish,
    Stash,
    PopStash,
    Branch {
        name: String,
        create: bool,
        base: Option<String>,
    },
    Detach(String),
    Track(String),
    Ignore(PathBuf),
}

#[derive(Clone, Debug, Copy)]
pub(super) enum After {
    Push,
    Sync,
}
impl Job {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Rebase(_) => "Rebase",
            Self::RebaseAbort => "Abort Rebase",
            Self::RebaseContinue => "Continue Rebase",
            Self::Merge(_) => "Merge Branch",
            Self::CherryPick(_) => "Cherry-Pick",
            Self::Submodules => "Update Submodules",
            Self::Init => "Initialize Repository",
            Self::Patch(patch) => {
                if patch.stage {
                    "Stage Change"
                } else {
                    "Unstage Change"
                }
            }
            Self::Stage(_) => "Stage Changes",
            Self::Unstage(_) => "Unstage Changes",
            Self::DiscardAll(_) => "Discard All Changes",
            Self::Discard(_) => "Discard Changes",
            Self::Commit { amend: true, .. } => "Commit (Amend)",
            Self::Commit { .. } => "Commit",
            Self::Fetch => "Fetch",
            Self::Pull => "Pull",
            Self::Push => "Push",
            Self::Sync => "Synchronize Changes",
            Self::Publish => "Publish Branch",
            Self::Stash => "Stash",
            Self::PopStash => "Pop Stash",
            Self::Detach(_) => "Checkout Detached",
            Self::Track(_) => "Track Remote Branch",
            Self::Branch { create: true, .. } => "Create Branch",
            Self::Branch { .. } => "Switch Branch",
            Self::Ignore(_) => "Add to .gitignore",
        }
    }
}

pub(super) struct Running {
    pub root: PathBuf,
    pub job: Job,
    pub rx: mpsc::Receiver<Result<String, String>>,
}
pub(super) struct Confirm {
    pub root: PathBuf,
    pub job: Job,
    pub question: String,
    pub accept: &'static str,
}

pub(super) fn completion(out: Output) -> Result<String, String> {
    let info = String::from_utf8_lossy(&out.stdout);
    let problem = String::from_utf8_lossy(&out.stderr);
    let combined = format!("{}\n{}", info.trim(), problem.trim())
        .trim()
        .to_owned();
    if out.status.success() {
        Ok(combined)
    } else if combined.is_empty() {
        Err(format!("Git exited with {}.", out.status))
    } else {
        Err(combined)
    }
}

fn run(cmd: &mut Command) -> Result<String, String> {
    completion(cmd.output().map_err(|e| e.to_string())?)
}

pub(super) fn relative<'a>(root: &Path, path: &'a Path) -> Result<&'a Path, String> {
    path.strip_prefix(root)
        .ok()
        .filter(|p| {
            !p.as_os_str().is_empty()
                && p.components()
                    .all(|v| matches!(v, std::path::Component::Normal(_)))
        })
        .ok_or_else(|| "Choose a file in the current repository.".into())
}

fn index(root: &Path, items: &[Entry], stage: bool) -> Result<String, String> {
    if items.is_empty() {
        return Ok(String::new());
    }
    let unborn = !stage && repository::read(root, &["rev-parse", "--verify", "HEAD"]).is_err();
    let mut paths = std::collections::BTreeSet::new();
    for entry in items {
        paths.insert(relative(root, &entry.path)?);
        if let Some(from) = entry.from.as_deref() {
            paths.insert(relative(root, from)?);
        }
    }
    // Bound the command line on Windows. Paths always remain OsStr
    // arguments, never interpolated into shell commands or Git glob syntax.
    let paths = paths.into_iter().collect::<Vec<_>>();
    for chunk in paths.chunks(64) {
        let mut cmd = command(root);
        if stage {
            cmd.args(["add", "-A", "--"]);
        } else if unborn {
            cmd.args(["rm", "--cached", "-q", "-f", "--ignore-unmatch", "--"]);
        } else {
            cmd.args(["restore", "--staged", "--"]);
        }
        run(cmd.args(chunk))?;
    }
    Ok(String::new())
}

fn ignore(root: &Path, file: &Path) -> Result<String, String> {
    use std::io::Write;
    let mut rule = String::from("/");
    let path = relative(root, file)?
        .to_str()
        .ok_or("Path cannot be represented in .gitignore.")?;
    if path.contains(['\n', '\r']) {
        return Err("This file name includes a newline.".into());
    }
    for c in path.chars() {
        if c == std::path::MAIN_SEPARATOR {
            rule.push('/');
        } else {
            if matches!(c, '*' | '?' | '[' | ']' | '\\' | ' ') {
                rule.push('\\');
            }
            rule.push(c);
        }
    }
    let dest = root.join(".gitignore");
    if dest.is_symlink() {
        return Err("Edit the .gitignore symlink target directly.".into());
    }
    let old = match fs::read_to_string(&dest) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    if old.lines().any(|s| s == rule) {
        return Ok(String::new());
    }
    let eol = if old.contains("\r\n") { "\r\n" } else { "\n" };
    let prefix = if old.is_empty() || old.ends_with('\n') {
        ""
    } else {
        eol
    };
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dest)
        .map_err(|e| e.to_string())?;
    file.write_all(format!("{prefix}{rule}{eol}").as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(rule)
}

pub(super) fn execute(root: &Path, job: &Job) -> Result<String, String> {
    let git = || command(root);
    match job {
        Job::RebaseAbort => run(git().args(["rebase", "--abort"])),
        Job::RebaseContinue => run(git().args(["rebase", "--continue"])),
        Job::Rebase(target) | Job::Merge(target) | Job::CherryPick(target) => {
            if target.is_empty() || target.starts_with('-') || target.contains(['\r', '\n', '\0']) {
                return Err("Choose a valid revision.".into());
            }
            match job {
                Job::Merge(_) => run(git().args(["merge", "--no-edit", target])),
                Job::Rebase(_) => run(git().args(["rebase", target])),
                _ => run(git().args(["cherry-pick", target])),
            }
        }
        Job::Submodules => run(git().args(["submodule", "update", "--init", "--recursive"])),
        Job::Init => run(git().arg("init")),
        Job::Patch(patch) => patch.apply(root),
        Job::Stage(entries) => index(root, entries, true),
        Job::Unstage(entries) => index(root, entries, false),
        Job::DiscardAll(entries) => {
            let current = repository::inspect(root, "mixed")?;
            if entries.iter().any(|e| {
                !current
                    .entries
                    .iter()
                    .any(|f| f.path == e.path && f.code == e.code && !f.index())
            }) {
                return Err(
                    "The list of changes has changed. Review the files and try again.".into(),
                );
            }
            for entry in entries {
                execute(root, &Job::Discard(entry.clone()))?;
            }
            Ok(format!("Discarded {} changes.", entries.len()))
        }
        Job::Discard(e) => {
            let path = relative(root, &e.path)?;
            if e.index() || e.group == Group::Conflict {
                return Err("Resolve this change explicitly.".into());
            }
            if e.code == '?' {
                if !e.path.is_file() || e.path.is_dir() {
                    return Err("Choose a regular untracked file.".into());
                }
                file_ops::trash(&e.path).map_err(|err| err.to_string())?;
                Ok("Moved file to trash.".into())
            } else {
                run(git().args(["restore", "--worktree", "--"]).arg(path))
            }
        }
        Job::Commit {
            message,
            all,
            amend,
            ..
        } => {
            if message.trim().is_empty() {
                return Err("Enter a commit message.".into());
            }
            if *all {
                run(git().args(["add", "-A", "--", "."]))?;
            }
            let mut cmd = git();
            cmd.arg("commit");
            if *amend {
                cmd.arg("--amend");
            }
            run(cmd.arg("-m").arg(message.trim()))
        }
        Job::Fetch => run(git().args(["fetch", "--all"])),
        Job::Pull => run(git().args(["pull", "--ff-only"])),
        Job::Push => run(git().arg("push")),
        Job::Publish => run(git().args(["push", "--set-upstream", "origin", "HEAD"])),
        Job::Sync => {
            let pull = run(git().args(["pull", "--ff-only"]))?;
            let push = run(git().arg("push"))?;
            Ok(format!("{pull}\n{push}"))
        }
        Job::Stash => run(git().args(["stash", "push", "-u"])),
        Job::PopStash => run(git().args(["stash", "pop"])),
        Job::Branch { name, create, base } => {
            if name.is_empty() || name.starts_with('-') || name.contains(['\n', '\r', '\0']) {
                return Err("Enter a valid branch name.".into());
            }
            let mut cmd = git();
            cmd.arg("switch");
            if *create {
                cmd.arg("-c");
            }
            cmd.arg(name);
            if *create && let Some(commit) = base {
                if commit.is_empty() || !commit.bytes().all(|c| c.is_ascii_hexdigit()) {
                    return Err("Select a valid starting commit.".into());
                }
                cmd.arg(commit);
            }
            run(&mut cmd)
        }
        Job::Detach(commit) => {
            if commit.is_empty() || !commit.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err("Select a valid commit.".into());
            }
            run(git().args(["switch", "--detach", commit]))
        }
        Job::Track(name) => {
            if name.is_empty() || name.starts_with('-') {
                return Err("Select a valid branch.".into());
            }
            run(git().args(["switch", "--track", name]))
        }
        Job::Ignore(path) => ignore(root, path),
    }
}

impl VSCodeClone {
    pub(super) fn launch_git(&mut self, root: PathBuf, job: Job) {
        if !self.workspace_trusted || self.scope.root(&root).is_none() {
            self.trust_dialog_open = true;
            return;
        }
        if self.scm.running.is_some() {
            self.notify("A Git operation is already in progress.");
            return;
        }
        let discarded: &[Entry] = match &job {
            Job::Discard(e) => std::slice::from_ref(e),
            Job::DiscardAll(entries) => entries,
            _ => &[],
        };
        for entry in discarded {
            if self
                .tabs
                .iter()
                .chain(self.grid.other_tabs())
                .any(|t| t.path.as_ref() == Some(&entry.path) && t.dirty())
            {
                self.notify("Save or revert unsaved changes in the editor first.");
                return;
            }
            if let Ok(text) = fs::read_to_string(&entry.path) {
                Self::record_local_history_snapshot(&entry.path, &text);
            }
        }
        if let Job::Ignore(_) = &job
            && self
                .tabs
                .iter()
                .chain(self.grid.other_tabs())
                .any(|t| t.path.as_ref() == Some(&root.join(".gitignore")) && t.dirty())
        {
            self.notify("Save your pending .gitignore edits first.");
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.scm.running = Some(Running {
            root: root.clone(),
            job: job.clone(),
            rx,
        });
        std::thread::spawn(move || {
            let _ = tx.send(execute(&root, &job));
        });
    }
    pub(in crate::app) fn poll_git_action(&mut self, ctx: &egui::Context) {
        let Some(active) = self.scm.running.take() else {
            return;
        };
        let result = match active.rx.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => {
                self.scm.running = Some(active);
                ctx.request_repaint_after(Duration::from_millis(55));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err("Git operation stopped.".into()),
        };
        let label = active.job.label();
        match result {
            Ok(info) => {
                self.output_log
                    .push(format!("[Git] {label} · {}\n{info}", active.root.display()));
                if let Job::Commit { message, after, .. } = &active.job {
                    if self.scm.messages.get(&active.root) == Some(message) {
                        self.scm.messages.remove(&active.root);
                    }
                    if self.sidebar_visible
                        && self.activity == Activity::SourceControl
                        && self.scm.selected.as_ref() == Some(&active.root)
                    {
                        self.scm.focus_message();
                    }
                    if let Some(after) = after {
                        let job = match after {
                            After::Push => Job::Push,
                            After::Sync => Job::Sync,
                        };
                        self.queue_git(&active.root, job);
                    }
                }
                if matches!(
                    active.job,
                    Job::Rebase(_)
                        | Job::RebaseAbort
                        | Job::RebaseContinue
                        | Job::Merge(_)
                        | Job::CherryPick(_)
                        | Job::Submodules
                        | Job::Branch { .. }
                        | Job::Track(_)
                        | Job::Detach(_)
                        | Job::Pull
                        | Job::Sync
                        | Job::DiscardAll(_)
                        | Job::Discard(_)
                        | Job::PopStash
                        | Job::Stash
                        | Job::Ignore(_)
                ) {
                    self.refresh_files();
                    self.watch_workspace_files();
                }
            }
            Err(err) => {
                self.output_log.push(format!("[Git] {label} failed\n{err}"));
                let message = err
                    .lines()
                    .find(|l| !l.is_empty())
                    .unwrap_or("The operation failed.");
                self.notify(format!("Git: {message}"));
            }
        }
        self.git_status_dirty = true;
        self.scm.last_scan = None;
        self.scm.scan = None;
        ctx.request_repaint();
    }

    pub(super) fn discard_all(&mut self, repo: &Repository, group: Group) {
        let entries = repo
            .entries
            .iter()
            .filter(|e| e.group == group && matches!(group, Group::Working | Group::Untracked))
            .cloned()
            .collect::<Vec<_>>();
        if !entries.is_empty() {
            self.queue_git(&repo.root, Job::DiscardAll(entries));
        }
    }
    pub(in crate::app) fn toggle_git_entry(&mut self, root: &Path, e: &Entry) {
        self.queue_git(
            root,
            if e.index() {
                Job::Unstage(vec![e.clone()])
            } else {
                Job::Stage(vec![e.clone()])
            },
        );
    }
    pub(super) fn queue_git(&mut self, root: &Path, job: Job) {
        let confirm = match &job {
            Job::Rebase(revision)=>Some((format!("Rebase the current branch onto ‘{revision}’? Local commits will be rewritten."),"Rebase")),
            Job::RebaseAbort=>Some(("Abort the current rebase and discard any conflict resolutions made during it?".into(),"Abort Rebase")),
            Job::Merge(revision)=>Some((format!("Merge ‘{revision}’ into the current branch?"),"Merge")),
            Job::CherryPick(hash)=>Some((format!("Apply commit {} to the current branch?",hash.get(..8).unwrap_or(hash)),"Cherry-Pick")),
            Job::Submodules=>Some(("Initialize and update submodules recursively? Git may download content from remotes listed in this repository.".into(),"Update Submodules")),
            Job::DiscardAll(entries)=>Some((format!("Discard unstaged changes in {} files? Tracked files will be restored from the index. {} untracked files will be moved to the trash.",entries.len(),entries.iter().filter(|e|e.code=='?').count()),"Discard All Changes")),
            Job::Discard(entry) => {
                let file = entry.path.file_name().unwrap_or_default().to_string_lossy();
                Some(if entry.code == '?' {
                    (
                        format!("Move the untracked file ‘{file}’ to the trash?"),
                        "Move to Trash",
                    )
                } else {
                    (
                        format!(
                            "Discard the unstaged changes in ‘{file}’? This restores the version from the index."
                        ),
                        "Discard Changes",
                    )
                })
            }
            Job::Commit { amend: true, .. } => Some((
                "Replace the last commit with the current staged changes?".into(),
                "Amend Commit",
            )),
            Job::Sync if self.custom_setting("git.confirmSync", true) => Some((
                "This will pull and push commits between your local branch and its upstream."
                    .into(),
                "Synchronize Changes",
            )),
            Job::Publish => Some((
                "Publish the current branch to origin and set its upstream?".into(),
                "Publish Branch",
            )),
            Job::Push => Some((
                "Push commits from the current branch to its upstream?".into(),
                "Push",
            )),
            _ => None,
        };
        if let Some((question, accept)) = confirm {
            self.scm.view.cancel_focus = false;
            self.scm.confirm = Some(Confirm {
                root: root.into(),
                job,
                question,
                accept,
            });
        } else {
            self.launch_git(root.to_owned(), job);
        }
    }
    pub(super) fn start_commit(&mut self, repo: &Repository, all: bool, amend: bool) {
        self.commit_then(repo, all, amend, None);
    }
    pub(super) fn commit_then(
        &mut self,
        repo: &Repository,
        all: bool,
        amend: bool,
        after: Option<After>,
    ) {
        let message = self
            .scm
            .messages
            .get(&repo.root)
            .cloned()
            .unwrap_or_default();
        if message.trim().is_empty() {
            self.sidebar_visible = true;
            self.activity = Activity::SourceControl;
            self.scm.focus_message();
            self.notify("Enter a commit message.");
            return;
        }
        if repo.entries.is_empty() && !amend {
            self.notify("There are no changes to commit.");
            return;
        }
        if !repo.staged() && !all && !amend && !self.custom_setting("git.enableSmartCommit", false)
        {
            self.scm.view.cancel_focus = false;
            self.scm.confirm=Some(Confirm{root:repo.root.clone(),job:Job::Commit{message,all:true,amend:false,after},
                question:"There are no staged changes to commit. Stage all your changes and commit them directly?".into(),accept:"Yes"});
            return;
        }
        self.queue_git(
            &repo.root,
            Job::Commit {
                message,
                all: all || (!repo.staged() && !amend),
                amend,
                after,
            },
        );
    }
    pub(in crate::app) fn scm_command(&mut self, action: &str) {
        if !self.workspace_trusted {
            self.trust_dialog_open = true;
            return;
        }
        let Some(repo) = self.scm.active().cloned() else {
            self.activity = Activity::SourceControl;
            self.sidebar_visible = true;
            self.git_status_dirty = true;
            return;
        };
        let job = match action {
            "create-branch" => {
                self.create_git_branch(None);
                return;
            }
            "rebase" | "cherry-pick" | "merge" => {
                self.git_revision_picker(action);
                return;
            }
            "rebase-abort" => Job::RebaseAbort,
            "rebase-continue" => Job::RebaseContinue,
            "submodule-update" => Job::Submodules,
            "log-graph" => {
                self.sidebar_visible = true;
                self.activity = Activity::SourceControl;
                self.scm.view.no_graph = false;
                self.scm.view.graph_hidden = false;
                self.scm.view.history.go_to_head = true;
                self.scm.view.history.focused = true;
                self.scm.view.focus_list = false;
                self.editor_focused = false;
                self.editor_focus_request = false;
                self.git_status_dirty = true;
                return;
            }
            "stage" | "unstage" | "discard" => {
                let Some(path) = self
                    .tabs
                    .get(self.active_tab)
                    .and_then(|tab| tab.path.as_ref())
                else {
                    self.notify("Open a file in the repository first.");
                    return;
                };
                let Some(entry) = repo
                    .entries
                    .iter()
                    .find(|e| e.path == *path && e.index() == (action == "unstage"))
                    .cloned()
                else {
                    self.notify("There are no matching changes for this file.");
                    return;
                };
                match action {
                    "stage" => Job::Stage(vec![entry]),
                    "unstage" => Job::Unstage(vec![entry]),
                    _ => Job::Discard(entry),
                }
            }

            "commit" | "commit-all" | "amend" => {
                self.start_commit(&repo, action == "commit-all", action == "amend");
                return;
            }
            "stage-all" => Job::Stage(
                repo.entries
                    .iter()
                    .filter(|e| !e.index() && e.group != Group::Conflict)
                    .cloned()
                    .collect(),
            ),
            "unstage-all" => {
                Job::Unstage(repo.entries.iter().filter(|e| e.index()).cloned().collect())
            }
            "stash" => Job::Stash,
            "stash-pop" | "pop-stash" => Job::PopStash,
            "pull" => Job::Pull,
            "push" => Job::Push,
            "sync" => Job::Sync,
            "publish" => Job::Publish,
            "fetch" => Job::Fetch,
            _ => return,
        };
        self.queue_git(&repo.root, job);
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox() -> Option<tempfile::TempDir> {
        if crate::quiet_command("git")
            .arg("--version")
            .output()
            .is_err()
        {
            return None;
        }
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        execute(root, &Job::Init).unwrap();
        for (key, value) in [
            ("core.hooksPath", "disabled"),
            ("core.autocrlf", "false"),
            ("user.email", "test@example.invalid"),
            ("user.name", "Test Author"),
            ("commit.gpgSign", "false"),
        ] {
            run(command(root).args(["config", "--local", key, value])).unwrap();
        }
        Some(temp)
    }
    fn commit(root: &Path, all: bool, message: &str) -> String {
        execute(
            root,
            &Job::Commit {
                message: message.into(),
                all,
                amend: false,
                after: None,
            },
        )
        .unwrap();
        String::from_utf8(repository::read(root, &["log", "-1", "--pretty=%B"]).unwrap())
            .unwrap()
            .trim()
            .into()
    }

    #[test]
    fn stage_and_unstage_before_first_commit_only_affect_literal_names() {
        let Some(temp) = sandbox() else {
            return;
        };
        let root = temp.path();
        let file = root.join("-file [a].txt");
        let other = root.join("-file a.txt");
        fs::write(&file, "text").unwrap();
        fs::write(&other, "other").unwrap();
        let current = repository::inspect(root, "mixed").unwrap();
        let item = current.entry(&file).unwrap().clone();
        execute(root, &Job::Stage(vec![item])).unwrap();
        let current = repository::inspect(root, "mixed").unwrap();
        assert!(current.entry(&file).unwrap().index());
        assert_eq!(current.entry(&other).unwrap().code, '?');
        execute(
            root,
            &Job::Unstage(vec![current.entry(&file).unwrap().clone()]),
        )
        .unwrap();
        assert!(repository::read(root, &["ls-files"]).unwrap().is_empty());
        assert_eq!(fs::read_to_string(&file).unwrap(), "text");
    }

    #[test]
    fn discard_preserves_index_and_staged_commit_leaves_other_changes() {
        let Some(temp) = sandbox() else {
            return;
        };
        let root = temp.path();
        let file = root.join("space π.rs");
        let other = root.join("other.rs");
        fs::write(&file, "initial").unwrap();
        fs::write(&other, "original").unwrap();
        assert_eq!(commit(root, true, "baseline"), "baseline");
        fs::write(&file, "staged").unwrap();
        let item = repository::inspect(root, "mixed")
            .unwrap()
            .entry(&file)
            .unwrap()
            .clone();
        execute(root, &Job::Stage(vec![item])).unwrap();
        fs::write(&file, "working").unwrap();
        fs::write(&other, "unstaged").unwrap();
        let current = repository::inspect(root, "mixed").unwrap();
        let staged = current.entries.iter().find(|v| v.index()).unwrap();
        assert!(execute(root, &Job::Discard(staged.clone())).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "working");
        execute(root, &Job::Discard(current.entry(&file).unwrap().clone())).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "staged");
        assert_eq!(diff::git_text(root, &file, "HEAD").unwrap(), "initial");
        assert_eq!(
            commit(root, false, "title\n\nwith body"),
            "title\n\nwith body"
        );
        assert_eq!(diff::git_text(root, &file, "HEAD").unwrap(), "staged");
        assert_eq!(diff::git_text(root, &other, "HEAD").unwrap(), "original");
        assert_eq!(fs::read_to_string(&other).unwrap(), "unstaged");
    }
    #[test]
    fn rename_uses_both_names_and_unstage_preserves_worktree() {
        let Some(temp) = sandbox() else {
            return;
        };
        let root = temp.path();
        let source = root.join("before name");
        let destination = root.join("after name");
        fs::write(&source, "unchanged").unwrap();
        commit(root, true, "added");
        run(command(root).args(["mv", "--", "before name", "after name"])).unwrap();
        let current = repository::inspect(root, "mixed").unwrap();
        let shifted = current.entry(&destination).unwrap();
        assert_eq!(shifted.from.as_ref(), Some(&source));
        execute(root, &Job::Unstage(vec![shifted.clone()])).unwrap();
        assert_eq!(diff::git_text(root, &source, "").unwrap(), "unchanged");
        assert_eq!(diff::git_text(root, &destination, "").unwrap(), "");
        assert_eq!(fs::read_to_string(&destination).unwrap(), "unchanged");
        assert!(!source.exists());
    }

    #[test]
    fn gitignore_escapes_globs_deduplicates_and_preserves_crlf() {
        let Some(temp) = sandbox() else {
            return;
        };
        let root = temp.path();
        fs::write(root.join(".gitignore"), "one\r\ntwo").unwrap();
        let file = root.join("notes [one].txt");
        let other = root.join("notes o.txt");
        fs::write(&file, "literal").unwrap();
        fs::write(&other, "other").unwrap();
        execute(root, &Job::Ignore(file.clone())).unwrap();
        execute(root, &Job::Ignore(file.clone())).unwrap();
        let rules = fs::read_to_string(root.join(".gitignore")).unwrap();
        assert_eq!(rules, "one\r\ntwo\r\n/notes\\ \\[one\\].txt\r\n");
        let result = repository::inspect(root, "mixed").unwrap();
        assert!(result.entry(&file).is_none());
        assert!(result.entry(&other).is_some());
        assert!(ignore(root, &root.join("../other")).is_err());
    }

    #[test]
    fn branch_creation_validates_arguments_and_supports_an_explicit_base() {
        let Some(temp) = sandbox() else {
            return;
        };
        let root = temp.path();
        let source = root.join("readme");
        fs::write(&source, "one").unwrap();
        commit(root, true, "initial");
        let base = repository::inspect(root, "mixed").unwrap().head;
        fs::write(&source, "two").unwrap();
        commit(root, true, "second");
        let branch = |name: &str| Job::Branch {
            name: name.into(),
            create: true,
            base: Some(base.clone()),
        };
        assert!(execute(root, &branch("--help")).is_err());
        assert!(execute(root, &branch("bad name")).is_err());
        execute(root, &branch("feature/from-first")).unwrap();
        let current = repository::inspect(root, "mixed").unwrap();
        assert_eq!(current.branch, "feature/from-first");
        assert_eq!(current.head, base);
        assert_eq!(fs::read_to_string(&source).unwrap(), "one");
    }
}
