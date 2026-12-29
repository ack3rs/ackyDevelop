//! An open project's open pull requests and issues, for the status bar
//! (#92). Counted with `gh` on a worker thread, as the Welcome screen's
//! badges are, and again every Settings › GitHub › "Check for changes
//! every". Nothing is asked while the switch is off; the counts are
//! forgotten then, so stale numbers never show.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// What GitHub said. Either count may be missing (issues turned off for
/// the repository, say); with neither there's nothing to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Open {
    pub prs: Option<usize>,
    pub issues: Option<usize>,
    /// "owner/name", for links to the repository's pages.
    pub repo: Option<String>,
}

impl Open {
    /// The repository's page for `what` ("pulls", "issues"), when its name
    /// is known and safe to put in a link.
    pub fn url(&self, what: &str) -> Option<String> {
        let repo = self.repo.as_deref()?;
        let safe = repo.split('/').count() == 2
            && !repo
                .split('/')
                .any(|p| p.is_empty() || p == "." || p == "..")
            && repo
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'));
        safe.then(|| format!("https://github.com/{repo}/{what}"))
    }
}

pub struct Counts {
    root: PathBuf,
    open: Option<Open>,
    asked_at: Option<Instant>,
    asking: Option<Receiver<Option<Open>>>,
}

impl Counts {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            open: None,
            asked_at: None,
            asking: None,
        }
    }

    /// Each frame: take an answer that came, ask again when `every` has
    /// passed, and say what to show. Off: forget everything.
    pub fn tick(&mut self, ctx: &egui::Context, on: bool, every: Duration) -> Option<&Open> {
        if !on {
            *self = Self::new(std::mem::take(&mut self.root));
            return None;
        }
        let answer = self.asking.as_ref().map(|rx| rx.try_recv());
        if let Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) = answer {
            // A worker that died never answers: ask again when it's time.
            self.asking = None;
        }
        if let Some(Ok(open)) = answer {
            self.asking = None;
            // Keep the repository's name if this answer didn't get it.
            let repo = self.open.as_mut().and_then(|o| o.repo.take());
            self.open = open.map(|mut o| {
                o.repo = o.repo.or(repo);
                o
            });
        }
        let due = self.asked_at.is_none_or(|at| at.elapsed() >= every);
        // Tests never run the real gh (it may ask the network).
        if due && self.asking.is_none() && cfg!(not(test)) {
            self.ask(ctx);
        }
        if let Some(at) = self.asked_at {
            ctx.request_repaint_after(
                every
                    .saturating_sub(at.elapsed())
                    .max(Duration::from_secs(1)),
            );
        }
        self.open.as_ref()
    }

    /// Ask again at the next frame (a pull request was merged or closed).
    pub fn refresh(&mut self) {
        self.asked_at = None;
    }

    fn ask(&mut self, ctx: &egui::Context) {
        let (send, recv) = mpsc::channel();
        let root = self.root.clone();
        let known = self.open.as_ref().is_some_and(|o| o.repo.is_some());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(fetch(&root, !known));
            ctx.request_repaint();
        });
        self.asking = Some(recv);
        self.asked_at = Some(Instant::now());
    }

    #[cfg(test)]
    pub fn set_for_test(&mut self, open: Open) {
        self.open = Some(open);
        self.asked_at = Some(Instant::now());
    }
}

/// Count them; None when the project isn't on GitHub, gh is missing or
/// signed out, or neither list could be read.
fn fetch(root: &Path, with_repo: bool) -> Option<Open> {
    if !super::is_github_repo(root) || super::gh_binary().is_none() {
        return None;
    }
    let prs = crate::project_stats::gh_count(root, "pr");
    let issues = crate::project_stats::gh_count(root, "issue");
    if prs.is_none() && issues.is_none() {
        return None;
    }
    let repo = with_repo
        .then(|| {
            super::run_gh(
                root,
                &[
                    "repo",
                    "view",
                    "--json",
                    "nameWithOwner",
                    "--jq",
                    ".nameWithOwner",
                ],
            )
        })
        .flatten()
        .filter(|(ok, _)| *ok)
        .map(|(_, out)| String::from_utf8_lossy(&out).trim().to_owned())
        .filter(|s| !s.is_empty());
    Some(Open { prs, issues, repo })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_that_died_lets_the_next_ask_start() {
        let mut c = Counts::new(PathBuf::from("/p"));
        let (tx, rx) = std::sync::mpsc::channel();
        drop(tx);
        c.asking = Some(rx);
        c.asked_at = Some(Instant::now());
        c.tick(&egui::Context::default(), true, Duration::from_secs(60));
        assert!(c.asking.is_none(), "a dead worker never answers");
    }

    fn open(repo: &str) -> Open {
        Open {
            repo: Some(repo.to_owned()),
            ..Default::default()
        }
    }

    #[test]
    fn links_only_for_a_plain_owner_and_name() {
        assert_eq!(
            open("ack3rs/ackyDevelop").url("issues").as_deref(),
            Some("https://github.com/ack3rs/ackyDevelop/issues")
        );
        for bad in ["ack3rs", "a/b/c", "a/../b", "../x", "a/b?x=1", "a /b", "a/"] {
            assert_eq!(open(bad).url("issues"), None, "{bad}");
        }
        assert_eq!(Open::default().url("pulls"), None);
    }

    #[test]
    fn switched_off_forgets_the_counts() {
        let ctx = egui::Context::default();
        let mut counts = Counts::new(PathBuf::from("/w/a"));
        counts.set_for_test(Open {
            prs: Some(3),
            ..Default::default()
        });
        let every = Duration::from_secs(120);
        assert_eq!(counts.tick(&ctx, true, every).and_then(|o| o.prs), Some(3));
        assert_eq!(counts.tick(&ctx, false, every), None);
        assert_eq!(counts.tick(&ctx, true, every), None);
    }
}
