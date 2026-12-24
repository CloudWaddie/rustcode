//! Local window handoff. Each live window owns a private inbox and holds
//! an OS file lock for its whole lifetime. No listener on a network port.
//! The request is written atomically and claimed by rename, so a slow
//! window and a timeout can never both open the same file.
use crate::cli::{self, Launch, Request};
use std::{
    fs::{self, File, TryLockError},
    hash::{Hash, Hasher},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

const POLL: Duration = Duration::from_millis(80);
const TIMEOUT: Duration = Duration::from_secs(5);

fn prefix() -> String {
    let mut key = std::collections::hash_map::DefaultHasher::new();
    cli::config().extensions.hash(&mut key);
    cli::config().disable_extensions.hash(&mut key);
    format!(".window-v1-{:x}-", key.finish())
}

fn candidates(base: &Path) -> Vec<PathBuf> {
    let mut list = Vec::new();
    let Ok(entries) = fs::read_dir(base) else {
        return Vec::new();
    };
    let prefix = prefix();
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with(&prefix)
            || !entry.file_type().is_ok_and(|ty| ty.is_dir())
        {
            continue;
        }
        let path = entry.path();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if !entry
                .metadata()
                .is_ok_and(|data| data.permissions().mode() & 0o077 == 0)
            {
                continue;
            }
        }
        if let Ok(time) = fs::metadata(path.join("owner")).and_then(|m| m.modified()) {
            list.push((time, path));
        }
    }
    list.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    list.into_iter().map(|(_, p)| p).collect()
}

fn alive(owner: &File) -> bool {
    matches!(owner.try_lock(), Err(TryLockError::WouldBlock))
}

/// Returns false if no existing window received the request.
fn post(dir: &Path, request: &Request) -> io::Result<bool> {
    let Ok(owner) = File::options()
        .read(true)
        .write(true)
        .open(dir.join("owner"))
    else {
        return Ok(false);
    };
    if !alive(&owner) {
        return Ok(false);
    }
    let mut data = tempfile::Builder::new()
        .prefix("launch-")
        .tempfile_in(dir)?;
    serde_json::to_writer(data.as_file_mut(), request)?;
    data.flush()?;
    let path = data.path().with_extension("request");
    data.persist_noclobber(&path).map_err(|e| e.error)?;
    let received = path.with_extension("received");
    let reply = path.with_extension("reply");
    let start = Instant::now();
    loop {
        if let Ok(result) = fs::read_to_string(&reply) {
            let _ = fs::remove_file(&reply);
            if result != "ok" {
                return Err(io::Error::other(result));
            }
            break;
        }
        if !alive(&owner) {
            return Ok(false);
        }
        if start.elapsed() > TIMEOUT {
            if fs::remove_file(&path).is_ok() {
                return Ok(false);
            }
            if start.elapsed() > Duration::from_secs(30) {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "The window received the command but did not finish opening it.",
                ));
            }
        }
        std::thread::sleep(POLL);
    }
    if request.wait {
        while received.exists() && alive(&owner) {
            std::thread::sleep(POLL);
        }
    }
    Ok(true)
}

pub fn forward(launch: &Launch) -> io::Result<bool> {
    if launch.new_window
        || !(launch.reuse || (launch.request.has_editors() && !launch.request.has_workspace()))
    {
        return Ok(false);
    }
    let Some(base) = crate::app::config_dir() else {
        return Ok(false);
    };
    for dir in candidates(&base) {
        match post(&dir, &launch.request) {
            Ok(true) => return Ok(true),
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(false)
}

pub struct Server {
    owner: File,
    inbox: tempfile::TempDir,
    last_poll: Instant,
    focus: bool,
}

impl Server {
    pub fn start() -> Option<Self> {
        Self::create(&crate::app::config_dir()?).ok()
    }
    fn create(base: &Path) -> io::Result<Self> {
        fs::create_dir_all(base)?;
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let inbox = builder.prefix(&prefix()).tempdir_in(base)?;
        let owner = File::create_new(inbox.path().join("owner"))?;
        owner.try_lock().map_err(io::Error::from)?;
        Ok(Self {
            owner,
            inbox,
            last_poll: Instant::now() - POLL,
            focus: false,
        })
    }
    pub fn next(&mut self, focused: bool) -> Option<(Request, Reply)> {
        if focused && !self.focus {
            let _ = self.owner.set_modified(SystemTime::now());
        }
        self.focus = focused;
        if self.last_poll.elapsed() < POLL {
            return None;
        }
        self.last_poll = Instant::now();
        let mut entries = fs::read_dir(self.inbox.path())
            .ok()?
            .flatten()
            .filter(|f| {
                f.path().extension().is_some_and(|s| s == "request")
                    && f.file_type().is_ok_and(|t| t.is_file())
            })
            .collect::<Vec<_>>();
        entries.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
        for entry in entries {
            let path = entry.path();
            let received = path.with_extension("received");
            if fs::rename(&path, &received).is_err() {
                continue;
            }
            let token = Reply(received);
            let parsed = File::open(&token.0).and_then(|file| {
                if file.metadata()?.len() > 4 * 1024 * 1024 {
                    return Err(io::Error::other("Request too large."));
                }
                serde_json::from_reader::<_, Request>(file).map_err(io::Error::from)
            });
            // Remove the request payload as soon as it has been read. Only
            // the existence of the empty file is used for --wait.
            let _ = File::create(&token.0);
            match parsed {
                Ok(request) => return Some((request, token)),
                Err(err) => token.respond(Err(&err.to_string())),
            }
        }
        None
    }
}

pub struct Reply(PathBuf);
impl Reply {
    pub fn respond(&self, result: Result<(), &str>) {
        let body = result.map(|_| "ok").unwrap_or_else(|e| e);
        let _ = crate::storage::write_private(&self.0.with_extension("reply"), body.as_bytes());
    }
}
impl Drop for Reply {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_have_one_recipient_and_wait_until_closed() {
        let temp = tempfile::tempdir().unwrap();
        let mut server = Server::create(temp.path()).unwrap();
        let dir = server.inbox.path().to_owned();
        assert_eq!(candidates(temp.path()), [dir.clone()]);
        let client = std::thread::spawn(move || {
            post(
                &dir,
                &Request {
                    wait: true,
                    ..Default::default()
                },
            )
        });
        let start = Instant::now();
        let (request, reply) = loop {
            if let Some(request) = server.next(true) {
                break request;
            }
            assert!(start.elapsed() < TIMEOUT);
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(request.wait);
        reply.respond(Ok(()));
        std::thread::sleep(POLL * 2);
        assert!(!client.is_finished());
        assert!(server.next(true).is_none());
        drop(reply);
        assert!(client.join().unwrap().unwrap());
        drop(server);
        assert!(candidates(temp.path()).is_empty());
    }

    #[test]
    fn stale_windows_do_not_receive_requests() {
        let temp = tempfile::tempdir().unwrap();
        File::create(temp.path().join("owner")).unwrap();
        assert!(!post(temp.path(), &Request::default()).unwrap());
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }
}
