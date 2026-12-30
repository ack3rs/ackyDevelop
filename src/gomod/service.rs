//! The project's go.mod files, what's newer for each, and updating them
//! (#94). Everything slow runs on worker threads; [`Modules::tick`] takes
//! in their answers each frame.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use super::check::{self, Answer, Found, Report, Source};
use super::parse::{self, GoMod};
use super::version;

/// Runs `go` for updates; tests use a fake.
pub trait GoRunner: Send + Sync {
    fn run(&self, dir: &Path, args: &[&str]) -> Result<String, String>;
}

pub struct RealGo;

/// For tests that don't give their own: never runs anything.
struct NoGo;

impl GoRunner for NoGo {
    fn run(&self, _: &Path, _: &[&str]) -> Result<String, String> {
        Err("go isn't run in tests".into())
    }
}

impl GoRunner for RealGo {
    fn run(&self, dir: &Path, args: &[&str]) -> Result<String, String> {
        check::go(dir, args, &[], Duration::from_secs(300))
    }
}

/// How long results are trusted before checking again.
pub const MAX_AGE: Duration = Duration::from_secs(60 * 60);
/// How many checks run at once.
const AT_ONCE: usize = 4;
/// How long a finished line keeps its tick.
const TICK_FOR: Duration = Duration::from_secs(2);

/// A `require` line while updating.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineState {
    Idle,
    Busy,
    Done,
    Failed(String),
}

/// One go.mod's count, for the status bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModCount {
    pub gomod: PathBuf,
    pub direct: usize,
    pub indirect: usize,
}

/// The whole project, for the status bar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Each go.mod with updates, in path order.
    pub per_mod: Vec<ModCount>,
    pub total: usize,
    /// The first check is still running and nothing is known yet.
    pub checking: bool,
    /// Lines whose update failed.
    pub failed: usize,
    /// The project's go.work, if it has one.
    pub work: Option<PathBuf>,
}

/// A check in progress for one module.
struct Round {
    answers: Receiver<Answer>,
    got: Vec<Answer>,
    expected: usize,
}

#[derive(Default)]
struct Entry {
    gomod: GoMod,
    skip: HashSet<String>,
    shown: Option<Report>,
    checked_at: Option<Instant>,
    round: Option<Round>,
    /// Check again at the next `want`.
    stale: bool,
}

/// What the update worker says.
enum Event {
    Started(PathBuf, String),
    Done(PathBuf, String),
    Failed(PathBuf, String, String),
    TidyFailed(PathBuf, String),
    /// A failed `go get` left this file alone: it was saved by hand while
    /// go ran, and putting it back would undo that.
    KeptSave(PathBuf),
    Finished(PathBuf),
    WorkSyncFailed(String),
    AllDone,
}

struct Run {
    events: Receiver<Event>,
    total: usize,
    done: usize,
}

pub struct Modules {
    sources: Vec<Arc<dyn Source>>,
    go: Arc<dyn GoRunner>,
    entries: HashMap<PathBuf, Entry>,
    root: Option<PathBuf>,
    /// The project's go.mod files and go.work, as last found.
    found: Option<(Vec<PathBuf>, Option<PathBuf>)>,
    finding: Option<Receiver<(Vec<PathBuf>, Option<PathBuf>)>>,
    run: Option<Run>,
    lines: HashMap<(PathBuf, String), (LineState, Instant)>,
    finished: Vec<PathBuf>,
    pub max_age: Duration,
    /// Checks running, and a wake-up when one ends.
    limit: Arc<(std::sync::Mutex<usize>, std::sync::Condvar)>,
    /// go.mod files saved by hand during the current update (#95).
    hand_saved: Arc<std::sync::Mutex<HashSet<PathBuf>>>,
}

/// Every go.mod under `root` (the file walker's folders), and the go.work
/// at the root if there is one.
pub fn discover(root: &Path) -> (Vec<PathBuf>, Option<PathBuf>) {
    let mut mods: Vec<PathBuf> = crate::project_files::walk(root)
        .into_iter()
        .map(|(path, _)| path)
        .filter(|p| parse::is_go_mod(p))
        .collect();
    mods.sort();
    let work = Some(root.join("go.work")).filter(|w| w.is_file());
    (mods, work)
}

/// The same folder, however it was written.
fn same_dir(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    real(a) == real(b)
}

/// Each go.mod with what it requires and what to leave unmarked: its own
/// replaces, and, for a workspace member, the go.work's replaces and the
/// other members' module paths (Go builds those from their folders).
fn read_project(mods: &[PathBuf], work: Option<&Path>) -> Vec<(PathBuf, GoMod, HashSet<String>)> {
    let read = |p: &Path| std::fs::read_to_string(p).unwrap_or_default();
    let parsed: Vec<(PathBuf, GoMod)> = mods
        .iter()
        .map(|p| (p.clone(), parse::parse_mod(&read(p))))
        .collect();
    let work = work.map(|w| {
        (
            w.parent().unwrap_or(Path::new("")).to_path_buf(),
            parse::parse_work(&read(w)),
        )
    });
    let member = |gomod: &Path| {
        work.as_ref().is_some_and(|(root, w)| {
            let dir = gomod.parent().unwrap_or(Path::new(""));
            w.uses.iter().any(|u| same_dir(&root.join(&u.dir), dir))
        })
    };
    let members: HashSet<String> = parsed
        .iter()
        .filter(|(p, _)| member(p))
        .filter_map(|(_, m)| m.module.clone())
        .collect();
    parsed
        .into_iter()
        .map(|(path, gomod)| {
            let mut skip = gomod.replaced.clone();
            if member(&path) {
                skip.extend(members.iter().cloned());
                if let Some((_, w)) = &work {
                    skip.extend(w.replaced.iter().cloned());
                }
            }
            (path, gomod, skip)
        })
        .collect()
}

impl Modules {
    pub fn new(sources: Vec<Arc<dyn Source>>, go: Arc<dyn GoRunner>) -> Self {
        Self {
            sources,
            go,
            entries: HashMap::new(),
            root: None,
            found: None,
            finding: None,
            run: None,
            lines: HashMap::new(),
            finished: Vec::new(),
            max_age: MAX_AGE,
            limit: Arc::default(),
            hand_saved: Arc::default(),
        }
    }

    /// The real sources and `go`. In tests: none, and a `go` that says
    /// no, so nothing reaches the network.
    pub fn real() -> Self {
        if cfg!(test) {
            return Self::new(Vec::new(), Arc::new(NoGo));
        }
        Self::new(
            vec![Arc::new(check::Latest), Arc::new(check::Outdated)],
            Arc::new(RealGo),
        )
    }

    /// The go.mod in `dir` as last read for checking.
    pub fn gomod(&self, dir: &Path) -> Option<&GoMod> {
        self.entries.get(dir).map(|e| &e.gomod)
    }

    /// Each (path, newer version) to update in the go.mod in `dir`.
    pub fn pending(&self, dir: &Path) -> Vec<(String, String)> {
        self.behind(dir)
            .into_iter()
            .map(|(r, f)| (r.path, f.version))
            .collect()
    }

    /// Take in what the workers have found.
    pub fn tick(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.finding
            && let Ok(found) = rx.try_recv()
        {
            self.finding = None;
            self.take_project(found, ctx);
        }
        let root = self.root.clone();
        for (dir, entry) in &mut self.entries {
            let Some(round) = &mut entry.round else {
                continue;
            };
            while let Ok(answer) = round.answers.try_recv() {
                round.got.push(answer);
            }
            if round.got.len() < round.expected {
                continue;
            }
            let before = entry.shown.as_ref().map(|r| r.updates.len());
            let report = check::merge(&entry.gomod.requires, &entry.skip, &round.got);
            for (name, result) in &report.sources {
                if let Err(why) = result {
                    crate::activity::warn(
                        crate::activity::Kind::Language,
                        format!("{name} failed in {}: {why}", show(dir, root.as_deref())),
                    );
                }
            }
            let n = report.updates.len();
            if n > 0 && before != Some(n) {
                crate::activity::note(
                    crate::activity::Kind::Language,
                    format!(
                        "{n} newer {} in {}",
                        if n == 1 { "version" } else { "versions" },
                        show(&dir.join("go.mod"), root.as_deref())
                    ),
                );
            }
            entry.shown = Some(report);
            entry.checked_at = Some(Instant::now());
            entry.round = None;
        }
        self.take_events(ctx);
        // Ticks fade by themselves.
        if self
            .lines
            .values()
            .any(|(s, at)| *s == LineState::Done && at.elapsed() < TICK_FOR)
        {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// Check the module in `dir` if its results are missing, too old or
    /// marked stale.
    pub fn want(&mut self, dir: &Path, gomod: GoMod, skip: HashSet<String>, ctx: &egui::Context) {
        let entry = self.entries.entry(dir.to_path_buf()).or_default();
        entry.gomod = gomod;
        entry.skip = skip;
        let due = entry.stale
            || entry
                .checked_at
                .is_none_or(|at| at.elapsed() >= self.max_age);
        if !due || entry.round.is_some() {
            return;
        }
        entry.stale = false;
        let (send, answers) = mpsc::channel();
        // Never ask about a replaced module or a workspace member: go get
        // wouldn't, and the path may be private.
        let paths: Vec<String> = entry
            .gomod
            .requires
            .iter()
            .filter(|r| !entry.skip.contains(&r.path))
            .map(|r| r.path.clone())
            .collect();
        log_checking(dir, self.root.as_deref(), &paths, &entry.gomod, &entry.skip);
        for source in &self.sources {
            let (source, send, dir, paths, ctx, limit) = (
                source.clone(),
                send.clone(),
                dir.to_path_buf(),
                paths.clone(),
                ctx.clone(),
                self.limit.clone(),
            );
            std::thread::spawn(move || {
                // A few at a time: they share the module cache and network.
                let (count, freed) = &*limit;
                {
                    let mut n = count.lock().unwrap_or_else(|e| e.into_inner());
                    while *n >= AT_ONCE {
                        n = freed.wait(n).unwrap_or_else(|e| e.into_inner());
                    }
                    *n += 1;
                }
                let answer = source.ask(&dir, &paths);
                *count.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
                freed.notify_one();
                let _ = send.send((source.name(), answer));
                ctx.request_repaint();
            });
        }
        entry.round = Some(Round {
            answers,
            got: Vec::new(),
            expected: self.sources.len(),
        });
    }

    /// Some module's results are older than `max_age`.
    pub fn due(&self) -> bool {
        self.finding.is_none()
            && self.entries.values().any(|e| {
                e.round.is_none() && e.checked_at.is_some_and(|at| at.elapsed() >= self.max_age)
            })
    }

    /// How long until some module's results are too old.
    pub fn next_due(&self) -> Option<Duration> {
        self.entries
            .values()
            .filter_map(|e| e.checked_at)
            .map(|at| self.max_age.saturating_sub(at.elapsed()))
            .min()
    }

    /// Each `require` in the go.mod in `dir` that is still behind what was
    /// found (never a version at or below the one written now), and what
    /// was found.
    pub fn behind(&self, dir: &Path) -> Vec<(parse::Require, Found)> {
        let (Some(entry), Some(report)) = (self.entries.get(dir), self.report(dir)) else {
            return Vec::new();
        };
        entry
            .gomod
            .requires
            .iter()
            .filter(|r| !entry.skip.contains(&r.path))
            .filter_map(|r| {
                let f = report.updates.get(&r.path)?;
                version::newer(&r.version, &f.version).then(|| (r.clone(), f.clone()))
            })
            .collect()
    }

    /// Check `dir` again at its next `want`.
    pub fn refresh(&mut self, dir: &Path) {
        if let Some(entry) = self.entries.get_mut(dir) {
            entry.stale = true;
        }
    }

    /// `path` (a go.mod or go.sum) was saved by hand. During an update, a
    /// `go get` that fails then leaves it as saved, not as it was before.
    pub fn saved_by_hand(&self, path: &Path) {
        if self.run.is_some()
            && let Ok(mut saved) = self.hand_saved.lock()
        {
            saved.insert(path.to_path_buf());
        }
    }

    /// What's newer for the module in `dir`: the last finished check, or
    /// while the first one runs, what has come in so far.
    pub fn report(&self, dir: &Path) -> Option<Report> {
        let entry = self.entries.get(dir)?;
        if let Some(shown) = &entry.shown {
            return Some(shown.clone());
        }
        let round = entry.round.as_ref().filter(|r| !r.got.is_empty())?;
        Some(check::merge(&entry.gomod.requires, &entry.skip, &round.got))
    }

    /// Find the project's go.mod files (again) and check each.
    pub fn watch_project(&mut self, root: &Path, ctx: &egui::Context) {
        self.root = Some(root.to_path_buf());
        let (send, recv) = mpsc::channel();
        let (root, ctx) = (root.to_path_buf(), ctx.clone());
        std::thread::spawn(move || {
            let _ = send.send(discover(&root));
            ctx.request_repaint();
        });
        self.finding = Some(recv);
    }

    /// Check every go.mod in the project again (the menu's Check for newer
    /// versions). Failed updates are forgotten: their "!" and the status
    /// bar's "failed" go until they fail again (#95).
    pub fn refresh_all(&mut self, ctx: &egui::Context) {
        for entry in self.entries.values_mut() {
            entry.stale = true;
        }
        self.lines
            .retain(|_, (state, _)| !matches!(state, LineState::Failed(_)));
        if let Some(root) = self.root.clone() {
            self.watch_project(&root, ctx);
        }
    }

    fn take_project(&mut self, found: (Vec<PathBuf>, Option<PathBuf>), ctx: &egui::Context) {
        // Forget go.mod files that are gone.
        let dirs: HashSet<PathBuf> = found
            .0
            .iter()
            .map(|p| p.parent().unwrap_or(Path::new("")).to_path_buf())
            .collect();
        self.entries.retain(|dir, _| dirs.contains(dir));
        for (path, gomod, skip) in read_project(&found.0, found.1.as_deref()) {
            let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
            self.want(&dir, gomod, skip, ctx);
        }
        self.found = Some(found);
    }

    /// What to leave unmarked in the go.mod in `dir`, as last read.
    pub fn skip(&self, dir: &Path) -> HashSet<String> {
        self.entries
            .get(dir)
            .map(|e| e.skip.clone())
            .unwrap_or_default()
    }

    pub fn summary(&self) -> Summary {
        let mut s = Summary {
            // Only before anything is known: looking again (after a save)
            // must not flash "Checking…".
            checking: self.finding.is_some() && self.found.is_none(),
            failed: self
                .lines
                .values()
                .filter(|(state, _)| matches!(state, LineState::Failed(_)))
                .count(),
            ..Summary::default()
        };
        let Some((mods, work)) = &self.found else {
            return s;
        };
        s.work.clone_from(work);
        for gomod in mods {
            let dir = gomod.parent().unwrap_or(Path::new(""));
            let Some(entry) = self.entries.get(dir) else {
                continue;
            };
            if entry.shown.is_none() && entry.round.is_some() {
                s.checking = true;
            }
            let (mut direct, mut indirect) = (0, 0);
            for (require, _) in self.behind(dir) {
                if require.indirect {
                    indirect += 1;
                } else {
                    direct += 1;
                }
            }
            if direct + indirect > 0 {
                s.total += direct + indirect;
                s.per_mod.push(ModCount {
                    gomod: gomod.clone(),
                    direct,
                    indirect,
                });
            }
        }
        s
    }

    /// Update each module (`dir`, its (path, version) pairs) one after
    /// another, then `go work sync` in `work_sync` if given. One run at a
    /// time: ignored while one is going.
    pub fn update(
        &mut self,
        work: Vec<(PathBuf, Vec<(String, String)>)>,
        work_sync: Option<PathBuf>,
        ctx: &egui::Context,
    ) {
        if self.run.is_some() {
            crate::activity::warn(
                crate::activity::Kind::Language,
                "Modules are already updating: try again when they're done",
            );
            return;
        }
        let total = work.iter().map(|(_, items)| items.len()).sum();
        for (dir, items) in &work {
            for (path, _) in items {
                self.lines.insert(
                    (dir.clone(), path.clone()),
                    (LineState::Busy, Instant::now()),
                );
            }
        }
        let (send, events) = mpsc::channel();
        let (go, ctx) = (self.go.clone(), ctx.clone());
        let hand_saved = self.hand_saved.clone();
        if let Ok(mut saved) = hand_saved.lock() {
            saved.clear();
        }
        std::thread::spawn(move || {
            let say = |e: Event| {
                let _ = send.send(e);
                ctx.request_repaint();
            };
            for (dir, items) in work {
                for (path, version) in items {
                    say(Event::Started(dir.clone(), format!("{path}@{version}")));
                    let saved: Vec<(PathBuf, Option<Vec<u8>>)> = ["go.mod", "go.sum"]
                        .iter()
                        .map(|f| (dir.join(f), std::fs::read(dir.join(f)).ok()))
                        .collect();
                    // Only saves made during this go get count.
                    if let Ok(mut hand) = hand_saved.lock() {
                        for (file, _) in &saved {
                            hand.remove(file);
                        }
                    }
                    match go.run(&dir, &["get", &format!("{path}@{version}")]) {
                        Ok(_) => say(Event::Done(dir.clone(), path)),
                        Err(why) => {
                            for (file, bytes) in &saved {
                                if hand_saved.lock().is_ok_and(|h| h.contains(file)) {
                                    say(Event::KeptSave(file.clone()));
                                    continue;
                                }
                                match bytes {
                                    Some(bytes) => {
                                        let _ = std::fs::write(file, bytes);
                                    }
                                    None => {
                                        let _ = std::fs::remove_file(file);
                                    }
                                }
                            }
                            say(Event::Failed(dir.clone(), path, why));
                        }
                    }
                }
                if let Err(why) = go.run(&dir, &["mod", "tidy"]) {
                    say(Event::TidyFailed(dir.clone(), why));
                }
                say(Event::Finished(dir));
            }
            if let Some(root) = work_sync
                && let Err(why) = go.run(&root, &["work", "sync"])
            {
                say(Event::WorkSyncFailed(why));
            }
            say(Event::AllDone);
        });
        self.run = Some(Run {
            events,
            total,
            done: 0,
        });
    }

    fn take_events(&mut self, ctx: &egui::Context) {
        use crate::activity::{self, Kind};
        let Some(run) = &mut self.run else { return };
        let root = self.root.clone();
        let mut over = false;
        while let Ok(event) = run.events.try_recv() {
            match event {
                Event::Started(dir, what) => activity::note(
                    Kind::Language,
                    format!("go get {what} in {}", show(&dir, root.as_deref())),
                ),
                Event::Done(dir, path) => {
                    run.done += 1;
                    self.lines
                        .insert((dir, path), (LineState::Done, Instant::now()));
                }
                Event::Failed(dir, path, why) => {
                    run.done += 1;
                    activity::error(Kind::Language, format!("Couldn't update {path}: {why}"));
                    self.lines
                        .insert((dir, path), (LineState::Failed(why), Instant::now()));
                }
                Event::TidyFailed(dir, why) => activity::warn(
                    Kind::Language,
                    format!(
                        "go mod tidy failed in {}: {why}",
                        show(&dir, root.as_deref())
                    ),
                ),
                Event::KeptSave(file) => activity::warn(
                    Kind::Language,
                    format!(
                        "Left {} as you saved it: an update failed while you saved it",
                        show(&file, root.as_deref())
                    ),
                ),
                Event::Finished(dir) => {
                    if let Some(entry) = self.entries.get_mut(&dir) {
                        entry.stale = true;
                    }
                    self.finished.push(dir);
                }
                Event::WorkSyncFailed(why) => {
                    activity::warn(Kind::Language, format!("go work sync failed: {why}"));
                }
                Event::AllDone => over = true,
            }
        }
        if over {
            self.run = None;
            ctx.request_repaint();
        }
    }

    /// How a `require` line is doing: Done only for a moment after.
    pub fn line_state(&self, dir: &Path, path: &str) -> LineState {
        match self.lines.get(&(dir.to_path_buf(), path.to_owned())) {
            Some((LineState::Done, at)) if at.elapsed() >= TICK_FOR => LineState::Idle,
            Some((state, _)) => state.clone(),
            None => LineState::Idle,
        }
    }

    /// Lines updated so far, of how many, while updating.
    pub fn progress(&self) -> Option<(usize, usize)> {
        self.run.as_ref().map(|r| (r.done, r.total))
    }

    /// Module folders whose update run has ended since the last call: their
    /// tabs take the new go.mod from disk.
    pub fn take_finished(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.finished)
    }
}

/// `path` relative to the project, for messages.
/// Which modules a check asks about, in Activity (#114): the line names
/// them; on hover, one a line, and those not asked.
fn log_checking(
    dir: &Path,
    root: Option<&Path>,
    paths: &[String],
    gomod: &GoMod,
    skip: &HashSet<String>,
) {
    if paths.is_empty() {
        return;
    }
    let file = show(&dir.join("go.mod"), root);
    let n = paths.len();
    let text = format!(
        "Checking {n} {} in {file}: {}",
        if n == 1 { "module" } else { "modules" },
        paths.join(", ")
    );
    let mut detail = format!(
        "Asking for newer versions of, in {file}:\n{}",
        paths.join("\n")
    );
    let skipped: Vec<&str> = gomod
        .requires
        .iter()
        .filter(|r| skip.contains(&r.path))
        .map(|r| r.path.as_str())
        .collect();
    if !skipped.is_empty() {
        detail.push_str(&format!(
            "\nNot asked, replaced or in the workspace: {}",
            skipped.join(", ")
        ));
    }
    crate::activity::add_with_detail(
        crate::activity::Kind::Language,
        crate::activity::Tone::Plain,
        text,
        detail,
    );
}

fn show(path: &Path, root: Option<&Path>) -> String {
    root.and_then(|r| path.strip_prefix(r).ok())
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(path)
        .display()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gomod::testing::{Fake, FakeGo};

    const GOMOD: &str = "module example.com/shop\n\nrequire (\n\tgolang.org/x/text v0.14.0\n\tgithub.com/google/uuid v1.6.0\n\tgolang.org/x/sync v0.6.0 // indirect\n)\n";

    fn ctx() -> egui::Context {
        egui::Context::default()
    }

    /// Tick until `done` holds (or fail after a few seconds).
    fn until(m: &mut Modules, done: impl Fn(&Modules) -> bool) {
        let ctx = ctx();
        let start = Instant::now();
        while !done(m) {
            assert!(start.elapsed() < Duration::from_secs(5), "timed out");
            m.tick(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn temp_module(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("acky-gomod-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("go.mod"), GOMOD).unwrap();
        std::fs::write(dir.join("go.sum"), "sum\n").unwrap();
        dir
    }

    fn versions(r: &Report) -> Vec<(String, String)> {
        r.updates
            .iter()
            .map(|(p, f)| (p.clone(), f.version.clone()))
            .collect()
    }

    #[test]
    fn first_answer_shows_before_round_ends() {
        let a = Fake::new("A", &[("golang.org/x/text", "v0.31.0")]);
        let (b, open) = Fake::gated("B", &[("golang.org/x/text", "v0.32.0")]);
        let mut m = Modules::new(vec![a, b], Arc::new(FakeGo::default()));
        let dir = PathBuf::from("/p");
        m.want(&dir, parse::parse_mod(GOMOD), HashSet::new(), &ctx());
        until(&mut m, |m| {
            m.report(&dir).is_some_and(|r| !r.updates.is_empty())
        });
        assert_eq!(
            versions(&m.report(&dir).unwrap()),
            [("golang.org/x/text".into(), "v0.31.0".into())]
        );
        open.send(()).unwrap();
        until(&mut m, |m| {
            m.report(&dir)
                .is_some_and(|r| r.updates["golang.org/x/text"].version == "v0.32.0")
        });
        assert_eq!(m.report(&dir).unwrap().sources.len(), 2);
    }

    #[test]
    fn new_round_keeps_old_report_until_done() {
        let a = Fake::new("A", &[("golang.org/x/text", "v0.31.0")]);
        let mut m = Modules::new(vec![a], Arc::new(FakeGo::default()));
        let dir = PathBuf::from("/p");
        m.want(&dir, parse::parse_mod(GOMOD), HashSet::new(), &ctx());
        until(&mut m, |m| m.report(&dir).is_some());
        // Now every source answers nothing new, slowly.
        let (b, open) = Fake::gated("B", &[]);
        m.sources = vec![b];
        m.refresh(&dir);
        m.want(&dir, parse::parse_mod(GOMOD), HashSet::new(), &ctx());
        for _ in 0..20 {
            m.tick(&ctx());
        }
        assert_eq!(m.report(&dir).unwrap().updates.len(), 1, "old result kept");
        open.send(()).unwrap();
        until(&mut m, |m| {
            m.report(&dir).is_some_and(|r| r.updates.is_empty())
        });
    }

    #[test]
    fn cache_lasts_an_hour_and_refresh_rechecks() {
        let a = Fake::new("A", &[]);
        let mut m = Modules::new(vec![a.clone()], Arc::new(FakeGo::default()));
        let dir = PathBuf::from("/p");
        let ask = |m: &mut Modules| m.want(&dir, parse::parse_mod(GOMOD), HashSet::new(), &ctx());
        ask(&mut m);
        until(&mut m, |m| m.report(&dir).is_some());
        ask(&mut m);
        until(&mut m, |m| m.entries[&dir].round.is_none());
        assert_eq!(*a.asked.lock().unwrap(), 1, "cached");
        m.refresh(&dir);
        ask(&mut m);
        until(&mut m, |m| m.entries[&dir].round.is_none());
        assert_eq!(*a.asked.lock().unwrap(), 2);
        m.max_age = Duration::ZERO;
        ask(&mut m);
        until(&mut m, |m| m.entries[&dir].round.is_none());
        assert_eq!(*a.asked.lock().unwrap(), 3, "too old");
    }

    #[test]
    fn skipped_paths_are_never_reported() {
        let a = Fake::new("A", &[("golang.org/x/text", "v0.31.0")]);
        let mut m = Modules::new(vec![a], Arc::new(FakeGo::default()));
        let dir = PathBuf::from("/p");
        let skip = HashSet::from(["golang.org/x/text".to_owned()]);
        m.want(&dir, parse::parse_mod(GOMOD), skip, &ctx());
        until(&mut m, |m| {
            m.report(&dir).is_some_and(|r| r.sources.len() == 1)
        });
        assert!(m.report(&dir).unwrap().updates.is_empty());
    }

    #[test]
    fn update_runs_each_module_then_tidy() {
        let dir = temp_module("each");
        let go = Arc::new(FakeGo::default());
        let mut m = Modules::new(vec![], go.clone());
        let items = vec![
            ("golang.org/x/text".to_owned(), "v0.31.0".to_owned()),
            ("golang.org/x/sync".to_owned(), "v0.18.0".to_owned()),
        ];
        m.update(vec![(dir.clone(), items)], None, &ctx());
        assert_eq!(m.progress(), Some((0, 2)));
        until(&mut m, |m| m.progress().is_none());
        let ran: Vec<String> = go.ran.lock().unwrap().iter().map(|r| r.1.clone()).collect();
        assert_eq!(
            ran,
            [
                "get golang.org/x/text@v0.31.0",
                "get golang.org/x/sync@v0.18.0",
                "mod tidy"
            ]
        );
        assert_eq!(m.line_state(&dir, "golang.org/x/text"), LineState::Done);
        assert_eq!(m.take_finished(), vec![dir.clone()]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_get_restores_files_and_marks_failed() {
        let dir = temp_module("fail");
        let go = Arc::new(FakeGo {
            fail: vec!["golang.org/x/text".into()],
            ..Default::default()
        });
        let mut m = Modules::new(vec![], go.clone());
        let items = vec![
            ("golang.org/x/text".to_owned(), "v0.31.0".to_owned()),
            ("golang.org/x/sync".to_owned(), "v0.18.0".to_owned()),
        ];
        m.update(vec![(dir.clone(), items)], None, &ctx());
        until(&mut m, |m| m.progress().is_none());
        // The failed one was put back; the one after it went in.
        assert_eq!(
            std::fs::read_to_string(dir.join("go.mod")).unwrap(),
            GOMOD.replace("golang.org/x/sync v0.6.0", "golang.org/x/sync v0.18.0")
        );
        assert_eq!(
            m.line_state(&dir, "golang.org/x/text"),
            LineState::Failed("go: golang.org/x/text: no matching versions".into())
        );
        assert_eq!(m.line_state(&dir, "golang.org/x/sync"), LineState::Done);
        assert_eq!(go.ran.lock().unwrap().len(), 3, "carried on, then tidy");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn check_again_forgets_failed_updates() {
        let dir = temp_module("fail-forget");
        let go = Arc::new(FakeGo {
            fail: vec!["golang.org/x/text".into()],
            ..Default::default()
        });
        let mut m = Modules::new(vec![], go);
        let items = vec![("golang.org/x/text".to_owned(), "v0.31.0".to_owned())];
        m.update(vec![(dir.clone(), items)], None, &ctx());
        until(&mut m, |m| m.progress().is_none());
        assert_eq!(m.summary().failed, 1);
        m.refresh_all(&ctx());
        assert_eq!(m.summary().failed, 0);
        assert_eq!(m.line_state(&dir, "golang.org/x/text"), LineState::Idle);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_second_update_while_one_runs_is_said_not_dropped() {
        let dir = temp_module("second-update");
        let (open, gate) = mpsc::channel();
        let go = Arc::new(FakeGo {
            gate: std::sync::Mutex::new(Some(gate)),
            ..Default::default()
        });
        let mut m = Modules::new(vec![], go.clone());
        let items = || vec![("golang.org/x/text".to_owned(), "v0.31.0".to_owned())];
        m.update(vec![(dir.clone(), items())], None, &ctx());
        m.update(vec![(dir.clone(), items())], None, &ctx());
        let said = crate::activity::newest_first()
            .into_iter()
            .any(|e| e.text.starts_with("Modules are already updating"));
        assert!(said);
        open.send(()).unwrap();
        until(&mut m, |m| m.progress().is_none());
        assert_eq!(go.commands(), ["get golang.org/x/text@v0.31.0", "mod tidy"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_get_keeps_a_go_mod_saved_by_hand_meanwhile() {
        let dir = temp_module("hand-save");
        let (open, gate) = mpsc::channel();
        let go = Arc::new(FakeGo {
            fail: vec!["golang.org/x/text".into()],
            gate: std::sync::Mutex::new(Some(gate)),
            ..Default::default()
        });
        let mut m = Modules::new(vec![], go);
        let items = vec![("golang.org/x/text".to_owned(), "v0.31.0".to_owned())];
        m.update(vec![(dir.clone(), items)], None, &ctx());
        // While go runs (it has scribbled already), go.mod is saved from the
        // editor.
        let gomod = dir.join("go.mod");
        let start = Instant::now();
        while std::fs::read_to_string(&gomod).unwrap() != "broken" {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        let mine = GOMOD.replace("module", "// mine\nmodule");
        std::fs::write(&gomod, &mine).unwrap();
        m.saved_by_hand(&gomod);
        open.send(()).unwrap();
        until(&mut m, |m| m.progress().is_none());
        // The save stays: putting the old go.mod back would undo it.
        assert_eq!(std::fs::read_to_string(&gomod).unwrap(), mine);
        let said = crate::activity::newest_first()
            .into_iter()
            .any(|e| e.text.starts_with("Left ") && e.text.contains("go.mod as you saved it"));
        assert!(said);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tidy_failure_is_only_a_warning() {
        let dir = temp_module("tidy");
        let go = Arc::new(FakeGo {
            tidy_fails: true,
            ..Default::default()
        });
        let mut m = Modules::new(vec![], go);
        m.update(
            vec![(
                dir.clone(),
                vec![("golang.org/x/text".into(), "v0.31.0".into())],
            )],
            None,
            &ctx(),
        );
        until(&mut m, |m| m.progress().is_none());
        assert_eq!(m.line_state(&dir, "golang.org/x/text"), LineState::Done);
        assert_eq!(m.summary().failed, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn workspace_update_runs_work_sync() {
        let a = temp_module("ws-a");
        let b = temp_module("ws-b");
        let go = Arc::new(FakeGo::default());
        let mut m = Modules::new(vec![], go.clone());
        let root = std::env::temp_dir();
        m.update(
            vec![
                (
                    a.clone(),
                    vec![("golang.org/x/text".into(), "v0.31.0".into())],
                ),
                (
                    b.clone(),
                    vec![("golang.org/x/sync".into(), "v0.18.0".into())],
                ),
            ],
            Some(root.clone()),
            &ctx(),
        );
        until(&mut m, |m| m.progress().is_none());
        let ran = go.ran.lock().unwrap().clone();
        assert_eq!(ran.last().unwrap(), &(root, "work sync".to_owned()));
        assert_eq!(ran.len(), 5);
        let mut finished = m.take_finished();
        finished.sort();
        let mut want = vec![a.clone(), b.clone()];
        want.sort();
        assert_eq!(finished, want);
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn discover_finds_go_mods_and_the_work_file() {
        let root = std::env::temp_dir().join(format!("acky-gomod-{}-discover", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["api", "worker", "vendor/x", ".hidden"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(root.join(dir).join("go.mod"), "module x\n").unwrap();
        }
        std::fs::write(root.join("go.work"), "use ./api\n").unwrap();
        let (mut mods, work) = discover(&root);
        mods.sort();
        assert_eq!(
            mods,
            vec![root.join("api/go.mod"), root.join("worker/go.mod")]
        );
        assert_eq!(work, Some(root.join("go.work")));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn project_summary_counts_direct_and_indirect_and_skips_members() {
        let root = std::env::temp_dir().join(format!("acky-gomod-{}-summary", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("api")).unwrap();
        std::fs::create_dir_all(root.join("lib")).unwrap();
        std::fs::write(
            root.join("api/go.mod"),
            "module example.com/api\nrequire (\n\texample.com/lib v0.0.0\n\tgolang.org/x/text v0.14.0\n\tgolang.org/x/sync v0.6.0 // indirect\n)\n",
        )
        .unwrap();
        std::fs::write(root.join("lib/go.mod"), "module example.com/lib\n").unwrap();
        std::fs::write(root.join("go.work"), "use (\n\t./api\n\t./lib\n)\n").unwrap();
        let a = Fake::new(
            "A",
            &[
                ("golang.org/x/text", "v0.31.0"),
                ("golang.org/x/sync", "v0.18.0"),
                ("example.com/lib", "v1.0.0"),
            ],
        );
        let mut m = Modules::new(vec![a], Arc::new(FakeGo::default()));
        m.watch_project(&root, &ctx());
        assert!(m.summary().checking);
        until(&mut m, |m| !m.summary().checking);
        let s = m.summary();
        assert_eq!(s.total, 2);
        assert_eq!(s.work, Some(root.join("go.work")));
        assert_eq!(
            s.per_mod,
            vec![ModCount {
                gomod: root.join("api/go.mod"),
                direct: 1,
                indirect: 1
            }]
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn skipped_paths_are_not_sent_to_sources() {
        let a = Fake::new("A", &[]);
        let mut m = Modules::new(vec![a.clone()], Arc::new(FakeGo::default()));
        let dir = PathBuf::from("/p");
        let skip = HashSet::from(["golang.org/x/text".to_owned()]);
        m.want(&dir, parse::parse_mod(GOMOD), skip, &ctx());
        until(&mut m, |m| {
            m.report(&dir).is_some_and(|r| r.sources.len() == 1)
        });
        let asked = a.paths.lock().unwrap().clone();
        assert!(
            !asked.contains(&"golang.org/x/text".to_owned()),
            "{asked:?}"
        );
        assert!(asked.contains(&"golang.org/x/sync".to_owned()));
    }

    #[test]
    fn pending_and_summary_ignore_versions_no_longer_newer() {
        let a = Fake::new("A", &[("golang.org/x/text", "v0.31.0")]);
        let mut m = Modules::new(vec![a], Arc::new(FakeGo::default()));
        let dir = PathBuf::from("/p");
        m.want(&dir, parse::parse_mod(GOMOD), HashSet::new(), &ctx());
        until(&mut m, |m| {
            m.report(&dir).is_some_and(|r| !r.updates.is_empty())
        });
        assert_eq!(
            m.pending(&dir),
            [("golang.org/x/text".to_owned(), "v0.31.0".to_owned())]
        );
        // Bumped by hand past what the old report says; its re-check is slow.
        let (slow, _gate) = Fake::gated("B", &[]);
        m.sources = vec![slow];
        m.refresh(&dir);
        let bumped = GOMOD.replace("text v0.14.0", "text v0.40.0");
        m.want(&dir, parse::parse_mod(&bumped), HashSet::new(), &ctx());
        assert!(m.pending(&dir).is_empty(), "never a downgrade");
    }

    #[test]
    fn due_once_results_are_too_old() {
        let a = Fake::new("A", &[]);
        let mut m = Modules::new(vec![a], Arc::new(FakeGo::default()));
        let dir = PathBuf::from("/p");
        m.want(&dir, parse::parse_mod(GOMOD), HashSet::new(), &ctx());
        until(&mut m, |m| m.report(&dir).is_some());
        assert!(!m.due());
        m.max_age = Duration::ZERO;
        assert!(m.due());
    }

    #[test]
    fn at_most_four_checks_run_at_once() {
        let mut fake = Fake::plain("A", &[]);
        fake.delay = Duration::from_millis(30);
        let a = Arc::new(fake);
        let mut m = Modules::new(vec![a.clone()], Arc::new(FakeGo::default()));
        for k in 0..12 {
            let dir = PathBuf::from(format!("/p{k}"));
            m.want(&dir, parse::parse_mod(GOMOD), HashSet::new(), &ctx());
        }
        until(&mut m, |m| {
            (0..12).all(|k| m.report(&PathBuf::from(format!("/p{k}"))).is_some())
        });
        let most = a.running.lock().unwrap().1;
        assert!((1..=4).contains(&most), "{most} at once");
    }

    #[test]
    fn looking_again_never_shows_checking() {
        let root = std::env::temp_dir().join(format!("acky-gomod-{}-again", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("go.mod"), GOMOD).unwrap();
        let a = Fake::new("A", &[("golang.org/x/text", "v0.31.0")]);
        let mut m = Modules::new(vec![a], Arc::new(FakeGo::default()));
        m.watch_project(&root, &ctx());
        until(&mut m, |m| !m.summary().checking);
        m.watch_project(&root, &ctx());
        assert!(!m.summary().checking, "no flash of Checking… on a save");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_removed_go_mod_is_never_due() {
        let root = std::env::temp_dir().join(format!("acky-gomod-{}-removed", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("old")).unwrap();
        std::fs::write(root.join("go.mod"), GOMOD).unwrap();
        std::fs::write(root.join("old/go.mod"), GOMOD).unwrap();
        let mut m = Modules::new(vec![Fake::new("A", &[])], Arc::new(FakeGo::default()));
        m.watch_project(&root, &ctx());
        until(&mut m, |m| {
            !m.summary().checking && m.entries.values().all(|e| e.round.is_none())
        });
        std::fs::remove_dir_all(root.join("old")).unwrap();
        m.max_age = Duration::ZERO;
        m.refresh_all(&ctx());
        assert!(!m.due(), "not while looking");
        until(&mut m, |m| {
            m.finding.is_none() && m.entries.values().all(|e| e.round.is_none())
        });
        m.max_age = Duration::from_secs(3600);
        assert!(!m.due());
        assert_eq!(m.entries.len(), 1, "the removed one is forgotten");
        let _ = std::fs::remove_dir_all(root);
    }
}
