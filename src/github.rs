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
    gh.args(args)
        .current_dir(dir)
        .env("GH_PROMPT_DISABLED", "1");
    run_limited(gh, timeout)
}

/// The most gh may print (on stdout or stderr) before it's stopped.
const MAX_GH_OUTPUT: usize = 8 << 20;

/// Run `cmd` in its own process group (gh, and the git it starts):
/// (succeeded, stdout, stderr). None when it won't start or takes longer
/// than `timeout`; either way the whole group is stopped (#102). Output
/// past [`MAX_GH_OUTPUT`] stops it too, as a failure.
fn run_limited(mut cmd: Command, timeout: Duration) -> Option<(bool, Vec<u8>, Vec<u8>)> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let mut child = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .process_group(0)
        .spawn()
        .ok()?;
    // Read as it comes (a full pipe would stall gh), up to the limit.
    let too_much = Arc::new(AtomicBool::new(false));
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let too_much = too_much.clone();
        std::thread::spawn(move || {
            let mut out = Vec::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(MAX_GH_OUTPUT as u64 + 1).read_to_end(&mut out);
            }
            if out.len() > MAX_GH_OUTPUT {
                too_much.store(true, Ordering::Relaxed);
            }
            out
        })
    };
    let stdout = read(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = read(child.stderr.take().map(|p| Box::new(p) as _));
    let over = "gh's output is over 8 MB".as_bytes().to_vec();
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < timeout && !too_much.load(Ordering::Relaxed) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                if let Some(group) = rustix::process::Pid::from_raw(child.id() as i32) {
                    let _ =
                        rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                if too_much.load(Ordering::Relaxed) {
                    return Some((false, stdout.join().ok()?, over));
                }
                return None;
            }
        }
    };
    let (out, err) = (stdout.join().ok()?, stderr.join().ok()?);
    if too_much.load(Ordering::Relaxed) {
        return Some((false, out, over));
    }
    Some((status.success(), out, err))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", script]);
        cmd
    }

    /// A timeout stops what gh started too, not only gh (#102).
    #[test]
    fn a_timeout_stops_what_gh_started() {
        let dir = std::env::temp_dir().join(format!("acky-gh-group-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pidfile = dir.join("pid");
        let script = format!("sleep 30 & echo $! > '{}'; wait", pidfile.display());
        let started = std::time::Instant::now();
        assert_eq!(run_limited(sh(&script), Duration::from_millis(300)), None);
        assert!(started.elapsed() < Duration::from_secs(5));
        let pid: i32 = std::fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let pid = rustix::process::Pid::from_raw(pid).unwrap();
        let gone = (0..40).any(|_| {
            std::thread::sleep(Duration::from_millis(50));
            rustix::process::test_kill_process(pid).is_err()
        });
        assert!(gone, "the sleep gh started is still running");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Reading stops past 8 MiB, and that's a failure, in time (#102).
    #[test]
    fn endless_output_is_cut_off() {
        let started = std::time::Instant::now();
        let (ok, out, err) = run_limited(sh("yes"), Duration::from_secs(60)).unwrap();
        assert!(!ok);
        assert!(out.len() <= MAX_GH_OUTPUT + 1, "{}", out.len());
        assert_eq!(String::from_utf8_lossy(&err), "gh's output is over 8 MB");
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn what_gh_prints_comes_back() {
        let got = run_limited(
            sh("echo out; echo err >&2; exit 3"),
            Duration::from_secs(10),
        );
        assert_eq!(got, Some((false, b"out\n".to_vec(), b"err\n".to_vec())));
    }
}
