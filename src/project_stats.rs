//! Badges on the Welcome screen's projects (#5): the problems a project had
//! when it was last open, its uncommitted files and how far it is ahead of
//! or behind its upstream (read with `git`, locally), and its open pull
//! requests and issues on GitHub (from the `gh` CLI when it's installed and
//! signed in; ackyDevelop keeps no tokens). Everything is worked out in the
//! background, and the GitHub counts are cached in the settings folder and
//! asked for again at most every [`GH_EVERY_SECS`], so the screen never
//! waits on the network. A count of zero isn't shown.
//!
//! With many projects it stays gentle: one worker at a time, one project
//! at a time with a pause between them, `git status` without submodules or
//! the insides of untracked folders, at most [`GH_PER_PASS`] projects asking
//! GitHub per showing (the longest unasked first), and each `gh` call cut
//! off after [`crate::github::GH_TIMEOUT`]. With the GitHub integration off
//! ([`ProjectStats::set_github`]) nothing asks GitHub, and its badges and
//! hint aren't shown.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};

pub use crate::github::GhHint;
use crate::github::{gh_binary, on_github, run_gh};

/// How often the GitHub counts are asked for again, per project.
pub const GH_EVERY_SECS: u64 = 15 * 60;
/// The most `gh` is asked to list; a full list shows as "100+".
pub const GH_LIMIT: usize = 100;
/// Projects that may ask GitHub in one showing of the Welcome screen.
pub const GH_PER_PASS: usize = 5;
/// Between one project's `git status` and the next.
const PAUSE: Duration = Duration::from_millis(30);

/// What's kept between runs, per project.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// (errors, warnings) when the project was last open.
    pub problems: Option<(usize, usize)>,
    pub prs: Option<usize>,
    pub issues: Option<usize>,
    /// When GitHub was last asked (seconds since 1970).
    pub gh_checked: u64,
    /// Asking failed for a reason the user can fix (#5).
    pub gh_failed: Option<GhHint>,
}

/// Worked out afresh each time the Welcome screen shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GitStats {
    /// Files changed, added or not yet tracked.
    pub changed: usize,
    pub ahead: usize,
    pub behind: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Error,
    Warning,
    /// Uncommitted changes.
    Changed,
    /// Open pull requests.
    Review,
    Plain,
}

/// One badge: an icon, a count and what it means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    pub icon: &'static str,
    pub text: String,
    pub tip: String,
    pub tone: Tone,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    projects: BTreeMap<PathBuf, Saved>,
}

/// The badges' data for every recent project.
#[derive(Default)]
pub struct ProjectStats {
    /// None: kept in memory only (tests).
    file: Option<PathBuf>,
    saved: Arc<Mutex<BTreeMap<PathBuf, Saved>>>,
    git: Arc<Mutex<HashMap<PathBuf, GitStats>>>,
    /// Each repository's main language, from its tracked files.
    languages: Arc<Mutex<HashMap<PathBuf, &'static str>>>,
    /// The projects last looked at, until the Welcome screen shows again.
    requested: Option<Vec<PathBuf>>,
    /// A worker is going: another waits for it.
    running: Arc<AtomicBool>,
    /// The GitHub integration (or its Welcome badges) is switched off.
    github_off: Arc<AtomicBool>,
}

impl ProjectStats {
    /// From `project-stats.toml` in the settings folder.
    pub fn load() -> Self {
        match crate::settings::config_dir() {
            Some(dir) => Self::from_file(dir.join("project-stats.toml")),
            None => Self::default(),
        }
    }

    pub fn from_file(file: PathBuf) -> Self {
        let projects = read(&file);
        Self {
            file: Some(file),
            saved: Arc::new(Mutex::new(projects)),
            ..Self::default()
        }
    }

    pub fn saved(&self, project: &Path) -> Option<Saved> {
        self.saved.lock().ok()?.get(project).copied()
    }

    /// Keep a project's problem counts; written only when they change.
    pub fn record_problems(&mut self, project: &Path, counts: (usize, usize)) {
        let changed = self.saved.lock().is_ok_and(|mut s| {
            let entry = s.entry(project.to_path_buf()).or_default();
            let changed = entry.problems != Some(counts);
            entry.problems = Some(counts);
            changed
        });
        if changed {
            write(self.file.as_deref(), &self.saved);
        }
    }

    /// Whether to ask GitHub, and show its badges and hint.
    pub fn set_github(&mut self, on: bool) {
        self.github_off.store(!on, Ordering::SeqCst);
    }

    /// Look again next time the Welcome screen shows (a project closed).
    pub fn invalidate(&mut self) {
        self.requested = None;
    }

    /// Work out the projects' Git stats, and their GitHub counts when due,
    /// in the background; once per showing of the Welcome screen.
    pub fn refresh(&mut self, projects: Vec<PathBuf>, ctx: &egui::Context) {
        if self.requested.as_ref() == Some(&projects) || self.running.load(Ordering::SeqCst) {
            return;
        }
        self.requested = Some(projects.clone());
        self.running.store(true, Ordering::SeqCst);
        let (file, saved, git, languages, running, ctx) = (
            self.file.clone(),
            self.saved.clone(),
            self.git.clone(),
            self.languages.clone(),
            self.running.clone(),
            ctx.clone(),
        );
        let github_off = self.github_off.clone();
        std::thread::spawn(move || {
            // Cleared however the worker ends, a panic included, so a
            // later pass isn't shut out.
            struct Done(Arc<AtomicBool>);
            impl Drop for Done {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::SeqCst);
                }
            }
            let _done = Done(running);
            // Local and quick: every project, one at a time.
            let mut in_git = Vec::new();
            for project in projects.iter().filter(|p| p.is_dir()) {
                if let Some(stats) = git_stats(project) {
                    if let Ok(mut g) = git.lock() {
                        g.insert(project.clone(), stats);
                    }
                    if let Some(language) = main_language(project)
                        && let Ok(mut l) = languages.lock()
                    {
                        l.insert(project.clone(), language);
                    }
                    in_git.push(project.clone());
                    ctx.request_repaint();
                }
                std::thread::sleep(PAUSE);
            }
            // The network: a few projects, the longest unasked first.
            if github_off.load(Ordering::SeqCst) {
                return;
            }
            let now = now();
            let turns = saved
                .lock()
                .map(|s| gh_turns(&in_git, &s, now))
                .unwrap_or_default();
            for project in turns {
                let github = crate::git::git(&project, &["remote", "-v"])
                    .is_ok_and(|out| on_github(&String::from_utf8_lossy(&out)));
                let (prs, issues) = if github {
                    (gh_count(&project, "pr"), gh_count(&project, "issue"))
                } else {
                    (None, None)
                };
                // Only a GitHub project can say gh needs something. Only the
                // active account counts: plain `gh auth status` fails when any
                // stored account's token is stale.
                let failed = if github {
                    let worked = prs.is_some() || issues.is_some();
                    let found = gh_binary().is_some();
                    let signed_in = !worked
                        && found
                        && run_gh(&project, &["auth", "status", "--active"])
                            .is_some_and(|(ok, _)| ok);
                    hint_for(found, signed_in, worked)
                } else {
                    None
                };
                if let Ok(mut s) = saved.lock() {
                    let entry = s.entry(project.clone()).or_default();
                    entry.prs = prs;
                    entry.issues = issues;
                    entry.gh_checked = now;
                    entry.gh_failed = failed;
                }
                write(file.as_deref(), &saved);
                ctx.request_repaint();
            }
        });
    }

    /// What to tell the user about gh, if any project's last try failed
    /// for a reason they can fix; installing comes before signing in.
    pub fn gh_hint(&self) -> Option<GhHint> {
        if self.github_off.load(Ordering::SeqCst) {
            return None;
        }
        let saved = self.saved.lock().ok()?;
        let failed: Vec<GhHint> = saved.values().filter_map(|s| s.gh_failed).collect();
        failed
            .iter()
            .find(|h| **h == GhHint::Install)
            .or(failed.first())
            .copied()
    }

    #[cfg(test)]
    pub fn set_for_test(&mut self, project: &Path, saved: Saved) {
        if let Ok(mut s) = self.saved.lock() {
            s.insert(project.to_path_buf(), saved);
        }
    }

    /// The language most of a repository's tracked source files are in.
    pub fn language(&self, project: &Path) -> Option<&'static str> {
        self.languages.lock().ok()?.get(project).copied()
    }

    /// A project's badges, in order.
    pub fn badges(&self, project: &Path) -> Vec<Badge> {
        let saved = self.saved(project);
        let git = self.git.lock().ok().and_then(|g| g.get(project).copied());
        let mut badges = badges_for(saved.as_ref(), git.as_ref());
        if self.github_off.load(Ordering::SeqCst) {
            badges.retain(|b| b.icon != icon::GIT_PULL_REQUEST && b.icon != icon::CIRCLE_DASHED);
        }
        badges
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn read(file: &Path) -> BTreeMap<PathBuf, Saved> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| toml::from_str::<File>(&t).ok())
        .map(|f| f.projects)
        .unwrap_or_default()
}

/// One writer at a time (the worker and the UI thread both write), each
/// writing the latest counts: the temporary file's name is shared.
static WRITING: Mutex<()> = Mutex::new(());

fn write(file: Option<&Path>, saved: &Mutex<BTreeMap<PathBuf, Saved>>) {
    let Some(file) = file else { return };
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(projects) = saved.lock().map(|s| s.clone()) else {
        return;
    };
    if let Ok(text) = toml::to_string(&File { projects }) {
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = crate::project_dir::write_atomic(file, &text);
    }
}

/// Uncommitted files and ahead/behind, from `git status`; None outside Git,
/// and for a folder inside someone else's repository (its figures would be
/// the repository's, and scanning it could be scanning a home folder).
pub fn git_stats(dir: &Path) -> Option<GitStats> {
    let top = crate::git::git(dir, &["rev-parse", "--show-toplevel"]).ok()?;
    let top = PathBuf::from(String::from_utf8_lossy(&top).trim());
    if top.canonicalize().ok()? != dir.canonicalize().ok()? {
        return None;
    }
    let out = crate::git::git(
        dir,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=normal",
            "--ignore-submodules=all",
        ],
    )
    .ok()?;
    Some(parse_git_status(&out))
}

/// The main language of the repository at `dir`, from `git ls-files`.
fn main_language(dir: &Path) -> Option<&'static str> {
    let out = crate::git::git(dir, &["ls-files", "-z"]).ok()?;
    let names = out
        .split(|b| *b == 0)
        .map(|n| String::from_utf8_lossy(n).into_owned());
    language_of(names)
}

/// Count each file by its language; markup and scripts count half, so a Go
/// project with many templates and a Makefile's helpers still reads as Go.
fn language_of(names: impl Iterator<Item = String>) -> Option<&'static str> {
    let mut counts: HashMap<&'static str, u32> = HashMap::new();
    for name in names {
        let ext = Path::new(&name)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let (language, weight) = match ext.as_str() {
            "go" => ("Go", 2),
            "rs" => ("Rust", 2),
            "py" => ("Python", 2),
            "ts" | "tsx" | "mts" | "cts" => ("TypeScript", 2),
            "js" | "jsx" | "mjs" | "cjs" => ("JavaScript", 2),
            "tf" => ("Terraform", 2),
            "rb" => ("Ruby", 2),
            "java" => ("Java", 2),
            "kt" | "kts" => ("Kotlin", 2),
            "swift" => ("Swift", 2),
            "c" | "h" => ("C", 2),
            "cpp" | "cc" | "cxx" | "hpp" => ("C++", 2),
            "cs" => ("C#", 2),
            "php" => ("PHP", 2),
            "dart" => ("Dart", 2),
            "ex" | "exs" => ("Elixir", 2),
            "zig" => ("Zig", 2),
            "lua" => ("Lua", 2),
            "vue" => ("Vue", 2),
            "svelte" => ("Svelte", 2),
            "html" | "htm" => ("HTML", 1),
            "css" | "scss" => ("CSS", 1),
            "sh" | "bash" | "zsh" => ("Shell", 1),
            _ => continue,
        };
        *counts.entry(language).or_default() += weight;
    }
    // Ties go to the name, so the answer doesn't change between runs.
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))
        .map(|(language, _)| language)
}

fn parse_git_status(out: &[u8]) -> GitStats {
    let mut stats = GitStats::default();
    let mut fields = out.split(|b| *b == 0).filter(|f| !f.is_empty());
    while let Some(field) = fields.next() {
        let line = String::from_utf8_lossy(field);
        if let Some(ab) = line.strip_prefix("# branch.ab ") {
            for part in ab.split_whitespace() {
                if let Some(n) = part.strip_prefix('+') {
                    stats.ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix('-') {
                    stats.behind = n.parse().unwrap_or(0);
                }
            }
        } else if line.starts_with('#') || line.starts_with('!') {
        } else {
            // A rename or copy is followed by its old path.
            if line.starts_with("2 ") {
                fields.next();
            }
            stats.changed += 1;
        }
    }
    stats
}

fn gh_due(checked: u64, now: u64) -> bool {
    now >= checked.saturating_add(GH_EVERY_SECS)
}

/// The projects whose GitHub counts are due, the longest unasked first
/// (never asked before ever asked), at most [`GH_PER_PASS`].
fn gh_turns(projects: &[PathBuf], saved: &BTreeMap<PathBuf, Saved>, now: u64) -> Vec<PathBuf> {
    let checked = |p: &PathBuf| saved.get(p).map_or(0, |s| s.gh_checked);
    let mut due: Vec<&PathBuf> = projects
        .iter()
        .filter(|p| gh_due(checked(p), now))
        .collect();
    // Stable: equal times keep the list's order.
    due.sort_by_key(|p| checked(p));
    due.into_iter().take(GH_PER_PASS).cloned().collect()
}

/// What a failed try at the counts means for the user.
fn hint_for(found: bool, signed_in: bool, worked: bool) -> Option<GhHint> {
    if worked {
        None
    } else if !found {
        Some(GhHint::Install)
    } else if !signed_in {
        Some(GhHint::SignIn)
    } else {
        // Signed in, yet it failed: the network, most likely. Nothing to fix.
        None
    }
}

/// `gh pr list` or `gh issue list`: the open ones, counted. None when gh
/// is missing, signed out, or can't tell the repository.
pub(crate) fn gh_count(dir: &Path, what: &str) -> Option<usize> {
    let limit = GH_LIMIT.to_string();
    let args = [
        what, "list", "--state", "open", "--json", "number", "--limit", &limit,
    ];
    match run_gh(dir, &args)? {
        (true, out) => count_json(&out),
        (false, _) => None,
    }
}

/// A GitHub count as shown: a full list is "100+".
pub fn gh_count_text(n: usize) -> String {
    if n >= GH_LIMIT {
        format!("{GH_LIMIT}+")
    } else {
        n.to_string()
    }
}

fn count_json(out: &[u8]) -> Option<usize> {
    serde_json::from_slice::<Vec<serde_json::Value>>(out)
        .ok()
        .map(|v| v.len())
}

/// The badges for what's known, left to right; a zero isn't shown.
fn badges_for(saved: Option<&Saved>, git: Option<&GitStats>) -> Vec<Badge> {
    let mut out = Vec::new();
    let plural = |n: usize, one: &str, many: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {many}")
        }
    };
    if let Some((errors, warnings)) = saved.and_then(|s| s.problems) {
        if errors > 0 {
            let tip = if warnings > 0 {
                format!(
                    "{} and {} when last open",
                    plural(errors, "error", "errors"),
                    plural(warnings, "warning", "warnings")
                )
            } else {
                format!("{} when last open", plural(errors, "error", "errors"))
            };
            out.push(Badge {
                icon: icon::WARNING_CIRCLE,
                text: errors.to_string(),
                tip,
                tone: Tone::Error,
            });
        } else if warnings > 0 {
            out.push(Badge {
                icon: icon::WARNING,
                text: warnings.to_string(),
                tip: format!("{} when last open", plural(warnings, "warning", "warnings")),
                tone: Tone::Warning,
            });
        }
    }
    if let Some(git) = git {
        if git.changed > 0 {
            out.push(Badge {
                icon: icon::PENCIL_SIMPLE,
                text: git.changed.to_string(),
                tip: format!(
                    "{} not committed",
                    plural(git.changed, "file changed,", "files changed,")
                ),
                tone: Tone::Changed,
            });
        }
        let mut ab = Vec::new();
        if git.ahead > 0 {
            ab.push(format!("↑{}", git.ahead));
        }
        if git.behind > 0 {
            ab.push(format!("↓{}", git.behind));
        }
        if !ab.is_empty() {
            out.push(Badge {
                icon: "",
                text: ab.join(" "),
                tip: format!(
                    "{} to push, {} to pull (as of the last fetch)",
                    plural(git.ahead, "commit", "commits"),
                    plural(git.behind, "commit", "commits")
                ),
                tone: Tone::Plain,
            });
        }
    }
    let count = gh_count_text;
    if let Some(prs) = saved.and_then(|s| s.prs).filter(|n| *n > 0) {
        out.push(Badge {
            icon: icon::GIT_PULL_REQUEST,
            text: count(prs),
            tip: format!("{} open pull requests on GitHub", count(prs)),
            tone: Tone::Review,
        });
    }
    if let Some(issues) = saved.and_then(|s| s.issues).filter(|n| *n > 0) {
        out.push(Badge {
            icon: icon::CIRCLE_DASHED,
            text: count(issues),
            tip: format!("{} open issues on GitHub", count(issues)),
            tone: Tone::Plain,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::repo;
    use std::fs;

    #[test]
    fn git_status_counts_changes_and_ahead_behind() {
        // porcelain v2 with -z: a rename carries its old path as a field.
        let out = b"# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -3\0\
1 .M N... 100644 100644 100644 a a a.go\0\
2 R. N... 100644 100644 100644 a a R100 new.go\0old.go\0\
? notes.txt\0";
        assert_eq!(
            parse_git_status(out),
            GitStats {
                changed: 3,
                ahead: 2,
                behind: 3
            }
        );
        assert_eq!(
            parse_git_status(b"# branch.head main\0"),
            GitStats::default()
        );
    }

    #[test]
    fn git_stats_reads_a_real_repository() {
        let dir = repo("acky-stats-");
        let top = dir.path().canonicalize().unwrap();
        fs::write(top.join("main.go"), "package main // changed\n").unwrap();
        fs::write(top.join("new.go"), "package main\n").unwrap();
        assert_eq!(
            git_stats(&top),
            Some(GitStats {
                changed: 2,
                ahead: 0,
                behind: 0
            })
        );
        let plain = tempfile::tempdir().unwrap();
        assert_eq!(git_stats(plain.path()), None, "not a repository");
    }

    #[test]
    fn a_plain_folder_inside_a_repository_has_no_git_stats() {
        // Its own figures only: not the enclosing repository's (a dotfiles
        // repo in the home folder would mean scanning all of it).
        let dir = repo("acky-stats-inside-");
        let top = dir.path().canonicalize().unwrap();
        fs::create_dir(top.join("plain")).unwrap();
        assert_eq!(git_stats(&top.join("plain")), None);
    }

    #[test]
    fn writers_at_the_same_time_leave_a_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("project-stats.toml");
        let stats = ProjectStats::from_file(file.clone());
        if let Ok(mut s) = stats.saved.lock() {
            for n in 0..300 {
                s.insert(PathBuf::from(format!("/w/project-{n}")), Saved::default());
            }
        }
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let (file, saved) = (file.clone(), stats.saved.clone());
                std::thread::spawn(move || {
                    for _ in 0..20 {
                        write(Some(&file), &saved);
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(read(&file).len(), 300, "a whole, readable file");
    }

    #[test]
    fn github_remotes_are_recognised() {
        assert!(on_github("origin\tgit@github.com:ack3rs/x.git (fetch)\n"));
        assert!(on_github("origin\thttps://github.com/ack3rs/x (fetch)\n"));
        assert!(!on_github("origin\tgit@gitlab.com:me/x.git (fetch)\n"));
        assert!(!on_github(""));
    }

    #[test]
    fn gh_is_asked_again_after_fifteen_minutes() {
        assert!(gh_due(0, 1_000_000), "never asked");
        assert!(!gh_due(1_000_000, 1_000_000 + 60));
        assert!(gh_due(1_000_000, 1_000_000 + GH_EVERY_SECS));
    }

    #[test]
    fn only_a_few_projects_ask_github_per_pass_oldest_first() {
        let p = |n: u32| PathBuf::from(format!("/w/p{n}"));
        let projects: Vec<PathBuf> = (0..9).map(p).collect();
        let now = 10_000_000;
        let mut saved = BTreeMap::new();
        // p0 was asked a minute ago: not due. The rest are due; p8 never asked.
        for (n, ago) in [(0, 60), (1, 5_000), (2, 90_000), (3, 4_000), (4, 3_000)] {
            saved.insert(
                p(n),
                Saved {
                    gh_checked: now - ago,
                    ..Saved::default()
                },
            );
        }
        let turns = gh_turns(&projects, &saved, now);
        assert_eq!(turns.len(), GH_PER_PASS);
        assert!(!turns.contains(&p(0)), "asked a minute ago");
        // Never asked first (in list order), then the longest ago.
        assert_eq!(turns[..4], [p(5), p(6), p(7), p(8)]);
        assert_eq!(turns[4], p(2));
    }

    #[test]
    fn a_second_pass_waits_for_the_first() {
        let ctx = egui::Context::default();
        let mut stats = ProjectStats::default();
        stats
            .running
            .store(true, std::sync::atomic::Ordering::SeqCst);
        stats.refresh(vec![PathBuf::from("/w/a")], &ctx);
        assert_eq!(stats.requested, None, "not started while one runs");
        stats
            .running
            .store(false, std::sync::atomic::Ordering::SeqCst);
        stats.refresh(vec![PathBuf::from("/nowhere")], &ctx);
        assert_eq!(stats.requested, Some(vec![PathBuf::from("/nowhere")]));
    }

    #[test]
    fn the_hint_says_what_gh_needs() {
        assert_eq!(hint_for(true, true, true), None, "it worked");
        assert_eq!(hint_for(false, false, false), Some(GhHint::Install));
        assert_eq!(hint_for(true, false, false), Some(GhHint::SignIn));
        assert_eq!(hint_for(true, true, false), None, "a network blip");
        assert!(GhHint::SignIn.text().contains("gh auth login"));
    }

    #[test]
    fn one_hint_for_all_projects_install_first() {
        let mut stats = ProjectStats::default();
        assert_eq!(stats.gh_hint(), None);
        stats.set_for_test(
            Path::new("/w/a"),
            Saved {
                gh_failed: Some(GhHint::SignIn),
                ..Saved::default()
            },
        );
        assert_eq!(stats.gh_hint(), Some(GhHint::SignIn));
        stats.set_for_test(
            Path::new("/w/b"),
            Saved {
                gh_failed: Some(GhHint::Install),
                ..Saved::default()
            },
        );
        assert_eq!(stats.gh_hint(), Some(GhHint::Install));
    }

    #[test]
    fn github_off_hides_pr_and_issue_badges_and_the_hint() {
        let mut stats = ProjectStats::default();
        let p = Path::new("/w/a");
        stats.set_for_test(
            p,
            Saved {
                problems: Some((1, 0)),
                prs: Some(3),
                issues: Some(2),
                gh_failed: Some(GhHint::SignIn),
                ..Saved::default()
            },
        );
        let icons = |s: &ProjectStats| s.badges(p).iter().map(|b| b.icon).collect::<Vec<_>>();
        assert!(icons(&stats).contains(&icon::GIT_PULL_REQUEST));
        assert!(icons(&stats).contains(&icon::CIRCLE_DASHED));
        assert!(stats.gh_hint().is_some());
        stats.set_github(false);
        assert!(!icons(&stats).contains(&icon::GIT_PULL_REQUEST));
        assert!(!icons(&stats).contains(&icon::CIRCLE_DASHED));
        assert_eq!(icons(&stats).len(), 1, "the error badge stays");
        assert_eq!(stats.gh_hint(), None);
    }

    #[test]
    fn github_off_never_asks_gh() {
        let dir = repo("acky-gh-off-");
        let top = dir.path().canonicalize().unwrap();
        crate::git::tests::git_isolated(
            &top,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/example/none.git",
            ],
        );
        let mut stats = ProjectStats::default();
        stats.set_github(false);
        let ctx = egui::Context::default();
        stats.refresh(vec![top.clone()], &ctx);
        let start = std::time::Instant::now();
        while stats.running.load(Ordering::SeqCst) {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(stats.git.lock().unwrap().contains_key(&top), "git half ran");
        assert_eq!(stats.saved(&top).map_or(0, |s| s.gh_checked), 0);
    }

    #[test]
    fn a_cache_from_before_the_hint_still_reads() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("project-stats.toml");
        fs::write(
            &file,
            "[projects.\"/w/a\"]\nproblems = [1, 0]\nprs = 2\ngh_checked = 5\n",
        )
        .unwrap();
        let s = ProjectStats::from_file(file)
            .saved(Path::new("/w/a"))
            .unwrap();
        assert_eq!(
            (s.problems, s.prs, s.gh_failed),
            (Some((1, 0)), Some(2), None)
        );
    }

    #[test]
    fn gh_lists_count_their_entries() {
        assert_eq!(count_json(br#"[{"number":1},{"number":7}]"#), Some(2));
        assert_eq!(count_json(b"[]"), Some(0));
        assert_eq!(count_json(b"not json"), None);
    }

    #[test]
    fn badges_show_only_what_is_there() {
        assert!(badges_for(None, None).is_empty());
        let quiet = Saved {
            problems: Some((0, 0)),
            prs: Some(0),
            issues: Some(0),
            gh_checked: 1,
            gh_failed: None,
        };
        assert!(badges_for(Some(&quiet), Some(&GitStats::default())).is_empty());

        let busy = Saved {
            problems: Some((2, 5)),
            prs: Some(GH_LIMIT),
            issues: Some(4),
            gh_checked: 1,
            gh_failed: None,
        };
        let git = GitStats {
            changed: 3,
            ahead: 1,
            behind: 0,
        };
        let shown: Vec<(String, Tone)> = badges_for(Some(&busy), Some(&git))
            .into_iter()
            .map(|b| (b.text, b.tone))
            .collect();
        assert_eq!(
            shown,
            [
                ("2".to_owned(), Tone::Error),
                ("3".to_owned(), Tone::Changed),
                ("↑1".to_owned(), Tone::Plain),
                (format!("{GH_LIMIT}+"), Tone::Review),
                ("4".to_owned(), Tone::Plain),
            ]
        );

        let warnings = Saved {
            problems: Some((0, 5)),
            ..Saved::default()
        };
        let b = badges_for(Some(&warnings), None);
        assert_eq!((b[0].text.as_str(), b[0].tone), ("5", Tone::Warning));
        assert_eq!(b[0].tip, "5 warnings when last open");
    }

    #[test]
    fn problems_are_kept_between_runs() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("project-stats.toml");
        let project = PathBuf::from("/work/shop");
        let mut stats = ProjectStats::from_file(file.clone());
        stats.record_problems(&project, (1, 2));
        let again = ProjectStats::from_file(file);
        assert_eq!(again.saved(&project).and_then(|s| s.problems), Some((1, 2)));
    }

    #[test]
    fn the_main_language_is_the_commonest_source() {
        let of = |names: &[&str]| language_of(names.iter().map(|n| (*n).to_owned()));
        assert_eq!(of(&["main.go", "go.mod", "README.md"]), Some("Go"));
        // Templates and scripts count half.
        assert_eq!(
            of(&["main.go", "a.html", "b.html", "c.html", "run.sh"]),
            Some("HTML")
        );
        assert_eq!(of(&["main.go", "a.html", "run.sh"]), Some("Go"));
        assert_eq!(of(&["main.tf", "vars.tf", "x.json"]), Some("Terraform"));
        assert_eq!(of(&["README.md", "data.json"]), None);
        assert_eq!(of(&["a.rs", "b.py"]), Some("Python"), "ties by name");
    }

    #[test]
    fn main_language_reads_a_real_repository() {
        let dir = repo("acky-language-");
        assert_eq!(main_language(dir.path()), Some("Go"));
    }
}
