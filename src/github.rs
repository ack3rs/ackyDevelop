//! GitHub, through the GitHub CLI (`gh`): ackyDevelop keeps no tokens of
//! its own. Shared by the Welcome screen's badges, the Pull Requests
//! panel and the status bar's counts. Every call here can wait on the network: never on the UI thread.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub mod counts;
pub mod pulls;

/// A `gh` call that takes longer is stopped.
pub const GH_TIMEOUT: Duration = Duration::from_secs(10);
/// Why there are no GitHub counts, when it's something to fix: shown once,
/// under the Welcome screen's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GhHint {
    Install,
    SignIn,
}

impl GhHint {
    pub fn text(self) -> &'static str {
        match self {
            Self::Install => "Install the GitHub CLI (gh) to see pull requests and issues here.",
            Self::SignIn => "Sign in with `gh auth login` to see pull requests and issues here.",
        }
    }
}

/// Whether `git remote -v` names GitHub.
pub fn on_github(remotes: &str) -> bool {
    remotes.contains("github.com")
}

/// Whether the repository at `dir` has a GitHub remote.
pub fn is_github_repo(dir: &Path) -> bool {
    crate::git::git(dir, &["remote", "-v"])
        .is_ok_and(|out| on_github(&String::from_utf8_lossy(&out)))
}

/// Run gh in `dir`: whether it succeeded, and what it printed. None when
/// it's missing, won't start, or takes longer than [`GH_TIMEOUT`].
pub fn run_gh(dir: &Path, args: &[&str]) -> Option<(bool, Vec<u8>)> {
    run(dir, args, GH_TIMEOUT).map(|(ok, out, _)| (ok, out))
}

/// How long an action (a checkout, a merge) may take: longer than a list.
pub const ACTION_TIMEOUT: Duration = Duration::from_secs(120);

/// Run gh in `dir`: Ok(what it printed), or Err(why, in gh's words).
pub fn gh(dir: &Path, args: &[&str], timeout: Duration) -> Result<Vec<u8>, String> {
    match run(dir, args, timeout) {
        None if gh_binary().is_none() => Err("The GitHub CLI (gh) isn't installed".to_owned()),
        None => Err(format!(
            "gh didn't answer within {} seconds",
            timeout.as_secs()
        )),
        Some((true, out, _)) => Ok(out),
        Some((false, out, err)) => {
            let err = String::from_utf8_lossy(&err);
            let out = String::from_utf8_lossy(&out);
            let why = if err.trim().is_empty() { out } else { err };
            Err(why.trim().to_owned())
        }
    }
}

/// Run gh: (succeeded, stdout, stderr). None when it's missing, won't
/// start, or takes longer than `timeout`.
fn run(dir: &Path, args: &[&str], timeout: Duration) -> Option<(bool, Vec<u8>, Vec<u8>)> {
    let mut gh = Command::new(gh_binary()?);
    // gh runs git in the repository: nothing the repository names (#38).
    // Network programs stay yours: `gh pr checkout` fetches (#102).
    crate::git::locked::lock_down(&mut gh, dir, false);
    let mut child = gh
        .args(args)
        .current_dir(dir)
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    // Read as it comes (a full pipe would stall gh), and stop it if the
    // network keeps it too long.
    let read = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut out);
            }
            out
        })
    };
    let stdout = read(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = read(child.stderr.take().map(|p| Box::new(p) as _));
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    Some((status.success(), stdout.join().ok()?, stderr.join().ok()?))
}

/// gh on PATH, or where Homebrew puts it (an app opened from the Finder
/// doesn't get the shell's PATH).
pub fn gh_binary() -> Option<PathBuf> {
    let on_path = std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join("gh"))
            .find(|p| p.is_file())
    });
    on_path.or_else(|| {
        ["/opt/homebrew/bin/gh", "/usr/local/bin/gh", "/usr/bin/gh"]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
    })
}
