//! Clone Repository and New Project (#69), from the Welcome screen.
//!
//! Both are made in a hidden folder next to where they'll go and moved into
//! place once complete. So a failure or Cancel leaves nothing behind, and
//! nothing that was there is ever written over.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use crate::git::clone;
use crate::{file_ops, makefile};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    Clone {
        address: String,
        to: PathBuf,
    },
    New {
        to: PathBuf,
        /// The Go module's path; None for an empty project.
        module: Option<String>,
        /// Make it a Git repository.
        git: bool,
    },
}

/// A plan being carried out on its own thread. Dropping it stops it.
pub struct Job {
    done: Receiver<Result<PathBuf, String>>,
    progress: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Job {
    pub fn start(plan: Plan, wake: impl Fn() + Send + 'static) -> Self {
        let (tx, done) = mpsc::channel();
        let progress = Arc::new(Mutex::new(String::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (shown, stopped) = (progress.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            let result = run(&plan, &stopped, &|line| {
                *shown.lock().unwrap_or_else(|e| e.into_inner()) = line;
                wake();
            });
            let _ = tx.send(result);
            wake();
        });
        Self {
            done,
            progress,
            stop,
            thread: Some(thread),
        }
    }

    /// The project's folder once it's ready, or why it isn't.
    pub fn poll(&self) -> Option<Result<PathBuf, String>> {
        match self.done.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("It stopped unexpectedly.".into())),
        }
    }

    /// Git's latest progress line.
    pub fn progress(&self) -> String {
        self.progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // It looks every few milliseconds; wait, so nothing is left behind.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The folder git would make for `address`: `git@host:me/app.git` → `app`.
pub fn clone_name(address: &str) -> String {
    let address = address.trim();
    let path = address.split_once("://").map_or(address, |(_, rest)| rest);
    let path = path.trim_end_matches('/');
    let name = path.rsplit(['/', ':']).next().unwrap_or_default();
    name.strip_suffix(".git").unwrap_or(name).to_owned()
}

fn module_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~')
}

/// A Go module path made from a project's name.
pub fn module_path(name: &str) -> String {
    let path: String = name
        .chars()
        .map(|c| if module_char(c) { c } else { '-' })
        .collect();
    match path.trim_matches(['-', '.']) {
        "" => "app".to_owned(),
        path => path.to_owned(),
    }
}

pub fn check_module(path: &str) -> Result<(), String> {
    let part = |p: &str| {
        !p.is_empty()
            && !p.starts_with(['.', '-'])
            && !p.ends_with('.')
            && p.chars().all(module_char)
    };
    match path.split('/').all(part) {
        true => Ok(()),
        false => Err("Enter a module path such as github.com/me/app.".into()),
    }
}

/// Where `name` goes in `folder`, if it can.
pub fn destination(folder: &str, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    file_ops::validate_name(name).map_err(|_| "Enter a name for the project's folder.")?;
    let folder = folder.trim();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let folder = match (folder.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        (None, Some(home)) if folder == "~" => home,
        _ => PathBuf::from(folder),
    };
    if !folder.is_absolute() || !folder.is_dir() {
        return Err("Choose a folder that exists.".into());
    }
    let to = folder.join(name);
    free(&to)?;
    Ok(to)
}

fn free(to: &Path) -> Result<(), String> {
    match to.symlink_metadata() {
        Ok(_) => Err(format!("{} already exists.", crate::projects::tilde(to))),
        Err(_) => Ok(()),
    }
}

fn run(plan: &Plan, stop: &AtomicBool, show: &dyn Fn(String)) -> Result<PathBuf, String> {
    let (Plan::Clone { to, .. } | Plan::New { to, .. }) = plan;
    free(to)?;
    let problem = |e: std::io::Error| e.to_string();
    let parent = to.parent().ok_or("Choose a folder that exists.")?;
    // Deleted with whatever is in it, unless the project is moved out.
    let stage = tempfile::Builder::new()
        .prefix(".acky-new-")
        .tempdir_in(parent)
        .map_err(problem)?;
    let made = stage.path().join("project");
    match plan {
        Plan::Clone { address, .. } => clone::clone(address, &made, stop, show)?,
        Plan::New { module, git, .. } => {
            fs::create_dir(&made).map_err(problem)?;
            if let Some(module) = module {
                go_module(&made, to, module).map_err(problem)?;
            }
            if *git {
                clone::init(&made)?;
            }
        }
    }
    if let Err(e) = file_ops::move_new(&made, to) {
        // Some disks can't rename without replacing. A folder only ever
        // replaces an empty one, so nothing can be lost.
        free(to)?;
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            return Err(problem(e));
        }
        fs::rename(&made, to).map_err(problem)?;
    }
    Ok(to.clone())
}

/// A Go module in `dir` that runs, for the project that will be at `to`.
fn go_module(dir: &Path, to: &Path, module: &str) -> std::io::Result<()> {
    // "go1.25.3"
    let version = crate::godoc::go(dir, &["env", "GOVERSION"]);
    let version = version.as_deref().and_then(|v| v.trim().strip_prefix("go"));
    let version = version.filter(|v| v.chars().all(|c| c.is_ascii_digit() || c == '.'));
    let version = version.unwrap_or("1.21");
    let app = module.rsplit('/').next().unwrap_or(module);
    for (file, text) in [
        ("go.mod", format!("module {module}\n\ngo {version}\n")),
        (
            "main.go",
            format!(
                "package main\n\nimport \"fmt\"\n\nfunc main() {{\n\tfmt.Println(\"Hello from {app}\")\n}}\n"
            ),
        ),
        ("Makefile", makefile::go_template(to, ".")),
        (
            ".gitignore",
            format!(
                "# Built program\n/{app}\n\n# Test output\n*.test\n*.out\n\n# Secrets\n.env\n\n.DS_Store\n"
            ),
        ),
    ] {
        fs::write(dir.join(file), text)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::repo;
    use std::time::{Duration, Instant};

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        (dir, path)
    }

    fn listing(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn finish(plan: Plan) -> Result<PathBuf, String> {
        let job = Job::start(plan, || {});
        let start = Instant::now();
        loop {
            if let Some(result) = job.poll() {
                return result;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn names_come_from_the_address_or_the_project() {
        for (address, name) in [
            ("https://github.com/me/app.git", "app"),
            ("https://github.com/me/app/", "app"),
            ("git@github.com:me/app.git", "app"),
            ("host:app", "app"),
            ("/srv/git/app.git/", "app"),
            ("ssh://git@host:2222/me/my.app", "my.app"),
            ("", ""),
            ("https://", ""),
        ] {
            assert_eq!(clone_name(address), name, "{address}");
        }
        assert_eq!(module_path("My app!"), "My-app");
        assert_eq!(module_path("été"), "t");
        assert_eq!(module_path("日本"), "app");
        assert!(check_module("github.com/me/app-2").is_ok());
        for bad in ["", "/a", "a/", "a//b", "a b", "a/.b", "a/..", "a\nb", "-a"] {
            assert!(check_module(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_destination_must_be_new_and_in_a_real_folder() {
        let (_dir, top) = folder();
        fs::create_dir(top.join("taken")).unwrap();
        let at = top.to_str().unwrap();
        assert_eq!(destination(at, " app ").unwrap(), top.join("app"));
        assert!(destination(at, "taken").unwrap_err().contains("already"));
        assert!(destination(at, "../x").is_err());
        assert!(destination(at, "").is_err());
        assert!(destination(top.join("no").to_str().unwrap(), "x").is_err());
        assert!(destination("relative", "x").is_err());
    }

    #[test]
    fn cloning_makes_the_folder_whole_or_not_at_all() {
        let source = repo("acky-clone-");
        let (_dir, top) = folder();
        let to = top.join("app");
        let clone = |address: &str| {
            finish(Plan::Clone {
                address: address.into(),
                to: to.clone(),
            })
        };
        let e = clone("/nowhere/at-all.git").unwrap_err();
        assert!(e.contains("does not exist"), "git's own words: {e}");
        assert!(!e.contains("Cloning into"), "{e}");
        assert_eq!(listing(&top), [""; 0]);
        // Not read as an option.
        assert!(clone("--upload-pack=touch pwned").is_err());
        assert_eq!(listing(&top), [""; 0]);

        assert_eq!(clone(source.path().to_str().unwrap()).unwrap(), to);
        assert_eq!(listing(&top), ["app"]);
        assert_eq!(listing(&to), [".git", "main.go"]);
        // Something's there now: left alone.
        fs::write(to.join("mine.txt"), "mine").unwrap();
        assert!(clone(source.path().to_str().unwrap()).is_err());
        assert!(to.join("mine.txt").exists());
        assert_eq!(listing(&top), ["app"]);
    }

    #[test]
    fn cancelling_a_clone_stops_git_and_cleans_up() {
        // Takes the call and never answers.
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let (_dir, top) = folder();
        let job = Job::start(
            Plan::Clone {
                address: format!("git://127.0.0.1:{port}/app"),
                to: top.join("app"),
            },
            || {},
        );
        server.set_nonblocking(true).unwrap();
        let start = Instant::now();
        let mut call = loop {
            if let Ok((call, _)) = server.accept() {
                break call;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "git never called"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        call.set_nonblocking(false).unwrap();
        assert!(job.poll().is_none());
        let start = Instant::now();
        drop(job);
        assert!(start.elapsed() < Duration::from_secs(3));
        assert_eq!(listing(&top), [""; 0]);
        // Git has hung up: there's only its request, then the end.
        call.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut rest = Vec::new();
        std::io::Read::read_to_end(&mut call, &mut rest).unwrap();
    }

    #[test]
    fn addresses_with_a_password_are_refused() {
        let (_dir, top) = folder();
        for address in [
            "https://me:hunter2@example.com/app.git",
            "https://ghp_abc@example.com/app.git",
        ] {
            let e = finish(Plan::Clone {
                address: address.into(),
                to: top.join("app"),
            })
            .unwrap_err();
            assert!(e.contains("password or token"), "{e}");
            assert!(!e.contains("hunter2"), "{e}");
        }
        assert!(clone::check_address("ssh://git@example.com:22/app").is_ok());
        assert!(clone::check_address("git@example.com:app").is_ok());
    }

    #[test]
    fn new_projects_are_empty_or_a_go_module_that_runs() {
        let (_dir, top) = folder();
        let to = top.join("empty");
        let empty = Plan::New {
            to: to.clone(),
            module: None,
            git: false,
        };
        assert_eq!(finish(empty.clone()).unwrap(), to);
        assert_eq!(listing(&to), [""; 0]);
        fs::write(to.join("mine.txt"), "mine").unwrap();
        assert!(finish(empty).is_err());
        assert_eq!(listing(&to), ["mine.txt"]);

        let to = top.join("My app");
        finish(Plan::New {
            to: to.clone(),
            module: Some("example.com/my-app".into()),
            git: true,
        })
        .unwrap();
        assert_eq!(
            listing(&to),
            [".git", ".gitignore", "Makefile", "go.mod", "main.go"]
        );
        let read = |f: &str| fs::read_to_string(to.join(f)).unwrap();
        assert!(read("go.mod").starts_with("module example.com/my-app\n\ngo 1."));
        assert!(read(".gitignore").contains("/my-app\n"));
        assert!(read("Makefile").contains("\tgo run .\n"));
        assert_eq!(listing(&top), ["My app", "empty"]);
        let out = std::process::Command::new("go")
            .args(["run", "."])
            .current_dir(&to)
            .output();
        if let Ok(out) = out {
            assert_eq!(String::from_utf8_lossy(&out.stdout), "Hello from my-app\n");
        }
    }
}
