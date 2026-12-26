//! GitHub, through the GitHub CLI (`gh`): ackyDevelop keeps no tokens of
//! its own. Shared by the Welcome screen's badges and the Pull Requests
//! panel. Every call here can wait on the network: never on the UI thread.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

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
    let mut gh = Command::new(gh_binary()?);
    // gh runs git in the repository: nothing the repository names (#38).
    crate::git::locked::lock_down(&mut gh, dir);
    let mut child = gh
        .args(args)
        .current_dir(dir)
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    // Read as it comes (a full pipe would stall gh), and stop it if the
    // network keeps it too long.
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        std::io::Read::read_to_end(&mut stdout, &mut out).map(|_| out)
    });
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < GH_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(50))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let out = reader.join().ok()?.ok()?;
    Some((status.success(), out))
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
