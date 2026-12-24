//! Parse native paths before creating the window, so a file argument is never
//! scanned as a directory and CLI-only operations also work without a display.
use crate::extensions::cli::{Action, Commands};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    sync::OnceLock,
};

const HELP: &str = r#"RustCode — desktop code editor

Usage: rust-code [options] [files, folders, or a .code-workspace file]

  -g, --goto FILE:LINE[:COLUMN]   Open the given one-based position
  -d, --diff LEFT RIGHT           Compare two text files side by side
  -n, --new-window                Open a separate window
  -r, --reuse-window              Open in the last active window
  -w, --wait                      Wait for the requested editors to close
  -a, --add FOLDER...             Add folders to the current workspace
      --user-data-dir DIR         Isolate settings, history and window state
      --extensions-dir DIR        Use a separate extensions directory
      --disable-extensions        Skip extension activation in this session
      --disable-extension ID      Disable one extension in this session
      --list-extensions           Print the installed extension IDs
      --show-versions             Include versions in the extension list
      --category CATEGORY         Limit the list to a category
      --install-extension SOURCE  Install a local VSIX or publisher.name[@version]
      --uninstall-extension ID    Uninstall an extension
      --locate-extension ID       Print its installation path
      --update-extensions         Update packages installed from Open VSX
      --force                     Allow reinstalling or downgrading a package
      --pre-release               Install a pre-release from Open VSX
  -v, --version                   Print the build version and architecture
  -h, --help                      Print this help
  --                              Treat remaining arguments as paths"#;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSpec {
    pub path: PathBuf,
    pub at: Option<(i64, i64)>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Request {
    pub folders: Vec<PathBuf>,
    pub files: Vec<FileSpec>,
    pub workspace_file: Option<PathBuf>,
    pub diff: Option<[PathBuf; 2]>,
    pub add: bool,
    pub wait: bool,
}
impl Request {
    pub fn has_workspace(&self) -> bool {
        self.workspace_file.is_some() || !self.folders.is_empty()
    }
    pub fn has_editors(&self) -> bool {
        self.diff.is_some() || !self.files.is_empty()
    }
}

#[derive(Default, Debug, Clone)]
pub struct Options {
    pub data: Option<PathBuf>,
    pub extensions: Option<PathBuf>,
    pub disable_extensions: bool,
    pub disabled: Vec<String>,
}

static OPTIONS: OnceLock<Options> = OnceLock::new();
pub fn config() -> &'static Options {
    OPTIONS.get_or_init(Default::default)
}
pub fn version() -> &'static str {
    option_env!("RUST_CODE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

#[derive(Default, Debug)]
pub struct Launch {
    pub request: Request,
    pub new_window: bool,
    pub reuse: bool,
    options: Options,
    pub extension_commands: Commands,
}

fn absolute(base: &Path, name: impl AsRef<Path>) -> PathBuf {
    let joined = base.join(name);
    // Do not resolve a file's final link: save and reveal should address
    // the path the user supplied. Normalize the parent when possible.
    if let (Some(parent), Some(leaf)) = (joined.parent(), joined.file_name()) {
        if let Ok(dir) = parent.canonicalize() {
            return dir.join(leaf);
        }
    }
    joined.canonicalize().unwrap_or(joined)
}

fn location(path: &OsStr) -> (PathBuf, Option<(i64, i64)>) {
    let Some(text) = path.to_str() else {
        return (path.into(), None);
    };
    let Some((before, last)) = text.rsplit_once(':') else {
        return (path.into(), None);
    };
    if let Ok(col) = last.parse::<i64>() {
        if let Some((base, line)) = before.rsplit_once(':')
            && !base.is_empty()
            && let Ok(line) = line.parse::<i64>()
        {
            return (base.into(), Some((line, col)));
        }
        if !before.is_empty() {
            return (before.into(), Some((col, 1)));
        }
    }
    (path.into(), None)
}

fn parse(args: impl IntoIterator<Item = OsString>, cwd: &Path) -> Result<Option<Launch>, String> {
    let mut args = args.into_iter();
    let mut launch = Launch::default();
    let mut paths = vec![];
    let mut goto = false;
    let mut files_only = false;
    while let Some(arg) = args.next() {
        if files_only {
            paths.push(arg);
            continue;
        }
        let text = arg.to_str().unwrap_or_default();
        let (flag, value) = text
            .split_once('=')
            .filter(|_| text.starts_with("--"))
            .map_or((text, None), |(k, v)| (k, Some(v)));
        let mut take = || -> Result<PathBuf, String> {
            let raw = value
                .map(OsString::from)
                .or_else(|| args.next())
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("{flag} requires a path"))?;
            Ok(absolute(cwd, raw))
        };
        match flag {
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(None);
            }
            "-v" | "--version" => {
                println!(
                    "{}\n{}-{}",
                    version(),
                    std::env::consts::OS,
                    std::env::consts::ARCH
                );
                return Ok(None);
            }
            "--" => files_only = true,
            "-n" | "--new-window" => {
                launch.new_window = true;
                launch.reuse = false;
            }
            "-r" | "--reuse-window" => {
                launch.new_window = false;
                launch.reuse = true;
            }
            "-a" | "--add" => {
                launch.request.add = true;
                launch.reuse = true;
            }
            "-g" | "--goto" => {
                goto = true;
                if let Some(v) = value {
                    paths.push(v.into());
                }
            }
            "-w" | "--wait" => launch.request.wait = true,
            "-d" | "--diff" => {
                if launch.request.diff.is_some() {
                    return Err("Specify only one comparison at a time.".into());
                }
                let left = take()?;
                let right = absolute(cwd, args.next().ok_or("--diff requires two file paths")?);
                if !left.is_file() || !right.is_file() {
                    return Err("--diff requires two existing regular files".into());
                }
                launch.request.diff = Some([left, right]);
            }
            "--user-data-dir" => launch.options.data = Some(take()?),
            "--extensions-dir" => launch.options.extensions = Some(take()?),
            "--disable-extensions" => launch.options.disable_extensions = true,
            "--list-extensions" => launch.extension_commands.list = true,
            "--show-versions" => launch.extension_commands.show_versions = true,
            "--pre-release" => launch.extension_commands.pre_release = true,
            "--force" => launch.extension_commands.force = true,
            "--update-extensions" => launch.extension_commands.actions.push(Action::Update),
            "--category"
            | "--install-extension"
            | "--uninstall-extension"
            | "--locate-extension"
            | "--disable-extension" => {
                let raw = value
                    .map(OsString::from)
                    .or_else(|| args.next())
                    .filter(|arg| !arg.is_empty() && !arg.to_string_lossy().starts_with("--"))
                    .ok_or_else(|| format!("{flag} requires an argument"))?;
                if flag == "--install-extension"
                    && Path::new(&raw)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("vsix"))
                {
                    launch
                        .extension_commands
                        .actions
                        .push(Action::Local(absolute(cwd, raw)));
                    continue;
                }
                let arg = raw
                    .into_string()
                    .map_err(|_| format!("Invalid argument for {flag}."))?;
                match flag {
                    "--category" => launch.extension_commands.category = Some(arg),
                    "--install-extension" => launch
                        .extension_commands
                        .actions
                        .push(Action::Registry(arg)),
                    "--uninstall-extension" => launch
                        .extension_commands
                        .actions
                        .push(Action::Uninstall(arg)),
                    "--locate-extension" => {
                        launch.extension_commands.actions.push(Action::Locate(arg))
                    }
                    _ => launch.options.disabled.push(arg.to_ascii_lowercase()),
                }
            }
            _ if flag.starts_with('-') => {
                return Err(format!(
                    "Unknown option {flag}. Run rust-code --help for supported options."
                ));
            }
            _ => paths.push(arg),
        }
    }
    if goto && paths.is_empty() {
        return Err("--goto requires a file name and position".into());
    }
    let req = &mut launch.request;
    for name in paths {
        if name.is_empty() {
            return Err("An empty path cannot be opened.".into());
        }
        let (path, at) = if goto && !cwd.join(&name).exists() {
            location(&name)
        } else {
            (PathBuf::from(name), None)
        };
        let path = absolute(cwd, path);
        if path.is_dir() {
            let path = path.canonicalize().unwrap_or(path);
            if !req.folders.contains(&path) {
                req.folders.push(path);
            }
        } else if path.is_file()
            && path.extension() == Some(OsStr::new("code-workspace"))
            && at.is_none()
        {
            if req.workspace_file.replace(path).is_some() {
                return Err("Open one workspace file at a time.".into());
            }
        } else if path.exists() && !path.is_file() {
            return Err(format!("{} is not a regular file.", path.display()));
        } else {
            req.files.push(FileSpec { path, at });
        }
    }
    if req.add && (req.folders.is_empty() || req.workspace_file.is_some() || req.has_editors()) {
        return Err("--add expects one or more existing folders.".into());
    }
    if req.diff.is_some() && (!req.files.is_empty() || req.has_workspace()) {
        return Err("Use --diff with just the two files to compare.".into());
    }
    if !launch.extension_commands.empty() && (req.has_workspace() || req.has_editors() || req.wait)
    {
        return Err("Run extension management separately from opening editors.".into());
    }
    if launch.extension_commands.empty()
        && (launch.extension_commands.category.is_some()
            || launch.extension_commands.show_versions
            || launch.extension_commands.pre_release
            || launch.extension_commands.force)
    {
        return Err("Specify an extension operation with these options.".into());
    }
    Ok(Some(launch))
}

pub fn from_env() -> Result<Option<Launch>, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let launch = parse(std::env::args_os().skip(1), &cwd)?;
    if let Some(launch) = &launch {
        let _ = OPTIONS.set(launch.options.clone());
    }
    Ok(launch)
}

pub fn new_window() -> Result<(), String> {
    open_window(&[])
}
pub fn open_window(paths: &[PathBuf]) -> Result<(), String> {
    let mut command = crate::quiet_command(std::env::current_exe().map_err(|e| e.to_string())?);
    command.arg("--new-window");
    let options = config();
    if let Some(dir) = &options.data {
        command.arg("--user-data-dir").arg(dir);
    }
    if let Some(dir) = &options.extensions {
        command.arg("--extensions-dir").arg(dir);
    }
    for id in &options.disabled {
        command.arg("--disable-extension").arg(id);
    }
    if options.disable_extensions {
        command.arg("--disable-extensions");
    }
    command
        .arg("--")
        .args(paths)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(root: &Path, args: &[&str]) -> Result<Launch, String> {
        parse(args.iter().map(OsString::from), root)?.ok_or("unexpected exit".into())
    }
    #[test]
    fn handles_drive_letters_and_colons() {
        assert_eq!(
            location(OsStr::new(r"C:\dev\file.rs:2:6")),
            (r"C:\dev\file.rs".into(), Some((2, 6)))
        );
        assert_eq!(
            location(OsStr::new("a:b:12")),
            ("a:b".into(), Some((12, 1)))
        );
        assert_eq!(
            location(OsStr::new("demo:note")),
            ("demo:note".into(), None)
        );
    }
    #[test]
    fn mixed_arguments_keep_their_order_and_do_not_create_files() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let l = run(
            &base,
            &[
                "--new-window",
                "-g",
                ".",
                "main.rs:3:6",
                "new file.md",
                "--",
                "-draft",
            ],
        )
        .unwrap();
        assert_eq!(l.request.folders, vec![base.clone()]);
        assert_eq!(l.request.files[0].at, Some((3, 6)));
        assert_eq!(l.request.files[2].path, base.join("-draft"));
        assert!(!base.join("new file.md").exists());
        assert!(l.new_window);
    }
    #[test]
    fn option_errors_do_not_become_editor_tabs() {
        let dir = tempfile::tempdir().unwrap();
        for args in [
            vec!["--unknown"],
            vec!["-d", "a"],
            vec!["--goto"],
            vec!["--add", "not-here"],
            vec!["--user-data-dir"],
        ] {
            assert!(run(dir.path(), &args).is_err());
        }
    }
}
