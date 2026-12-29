//! The project's go.mod files, what's newer for each, and updating them
//! (#94). Everything slow runs on worker threads; [`Modules::tick`] takes
//! in their answers each frame.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use super::check::{self, Found, Report, Source};
use super::parse::{self, GoMod};

/// Runs `go` for updates; tests use a fake.
pub trait GoRunner: Send + Sync {
    fn run(&self, dir: &Path, args: &[&str]) -> Result<String, String>;
}

pub struct RealGo;

impl GoRunner for RealGo {
    fn run(&self, dir: &Path, args: &[&str]) -> Result<String, String> {
        check::go(dir, args, &[], Duration::from_secs(300))
    }
}

/// How long results are trusted before checking again.
pub const MAX_AGE: Duration = Duration::from_secs(60 * 60);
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

type Answer = (&'static str, Result<HashMap<String, Found>, String>);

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
    let work = work.map(|w| (w.parent().unwrap_or(Path::new("")).to_path_buf(), parse::parse_work(&read(w))));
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
        }
    }

    pub fn real() -> Self {
        Self::new(
            vec![Arc::new(check::Latest), Arc::new(check::Outdated)],
            Arc::new(RealGo),
        )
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
            let Some(round) = &mut entry.round else { continue };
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
        let due = entry.stale || entry.checked_at.is_none_or(|at| at.elapsed() >= self.max_age);
        if !due || entry.round.is_some() {
            return;
        }
        entry.stale = false;
        let (send, answers) = mpsc::channel();
        let paths: Vec<String> = entry.gomod.requires.iter().map(|r| r.path.clone()).collect();
        for source in &self.sources {
            let (source, send, dir, paths, ctx) = (
                source.clone(),
                send.clone(),
                dir.to_path_buf(),
                paths.clone(),
                ctx.clone(),
            );
            std::thread::spawn(move || {
                let _ = send.send((source.name(), source.ask(&dir, &paths)));
                ctx.request_repaint();
            });
        }
        entry.round = Some(Round {
            answers,
            got: Vec::new(),
            expected: self.sources.len(),
        });
    }

    /// Check `dir` again at its next `want`.
    pub fn refresh(&mut self, dir: &Path) {
        if let Some(entry) = self.entries.get_mut(dir) {
            entry.stale = true;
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

    /// Check every go.mod in the project again.
    pub fn refresh_all(&mut self, ctx: &egui::Context) {
        for entry in self.entries.values_mut() {
            entry.stale = true;
        }
        if let Some(root) = self.root.clone() {
            self.watch_project(&root, ctx);
        }
    }

    fn take_project(&mut self, found: (Vec<PathBuf>, Option<PathBuf>), ctx: &egui::Context) {
        for (path, gomod, skip) in read_project(&found.0, found.1.as_deref()) {
            let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
            self.want(&dir, gomod, skip, ctx);
        }
        self.found = Some(found);
    }

    /// The project's go.mod files and go.work, as last found.
    pub fn project(&self) -> Option<&(Vec<PathBuf>, Option<PathBuf>)> {
        self.found.as_ref()
    }

    /// What to leave unmarked in the go.mod in `dir`, as last read.
    pub fn skip(&self, dir: &Path) -> HashSet<String> {
        self.entries.get(dir).map(|e| e.skip.clone()).unwrap_or_default()
    }

    pub fn summary(&self) -> Summary {
        let mut s = Summary {
            checking: self.finding.is_some(),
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
            let Some(entry) = self.entries.get(dir) else { continue };
            if entry.shown.is_none() && entry.round.is_some() {
                s.checking = true;
            }
            let Some(report) = self.report(dir) else { continue };
            let (mut direct, mut indirect) = (0, 0);
            for require in &entry.gomod.requires {
                if report.updates.contains_key(&require.path) {
                    if require.indirect {
                        indirect += 1;
                    } else {
                        direct += 1;
                    }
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
            return;
        }
        let total = work.iter().map(|(_, items)| items.len()).sum();
        for (dir, items) in &work {
            for (path, _) in items {
                self.lines
                    .insert((dir.clone(), path.clone()), (LineState::Busy, Instant::now()));
            }
        }
        let (send, events) = mpsc::channel();
        let (go, ctx) = (self.go.clone(), ctx.clone());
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
                    match go.run(&dir, &["get", &format!("{path}@{version}")]) {
                        Ok(_) => say(Event::Done(dir.clone(), path)),
                        Err(why) => {
                            for (file, bytes) in &saved {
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
                    self.lines.insert((dir, path), (LineState::Done, Instant::now()));
                }
                Event::Failed(dir, path, why) => {
                    run.done += 1;
                    activity::error(Kind::Language, format!("Couldn't update {path}: {why}"));
                    self.lines
                        .insert((dir, path), (LineState::Failed(why), Instant::now()));
                }
                Event::TidyFailed(dir, why) => activity::warn(
                    Kind::Language,
                    format!("go mod tidy failed in {}: {why}", show(&dir, root.as_deref())),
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
    use std::sync::Mutex;

    /// A source that answers `answer`, after `gate` lets it (if any).
    struct Fake {
        name: &'static str,
        answer: Result<HashMap<String, Found>, String>,
        gate: Option<Mutex<Receiver<()>>>,
        asked: Mutex<usize>,
    }

    impl Fake {
        fn new(name: &'static str, pairs: &[(&str, &str)]) -> Arc<Self> {
            Arc::new(Self::plain(name, pairs))
        }

        fn plain(name: &'static str, pairs: &[(&str, &str)]) -> Self {
            Self {
                name,
                answer: Ok(pairs
                    .iter()
                    .map(|(p, v)| {
                        (
                            p.to_string(),
                            Found {
                                version: v.to_string(),
                                time: None,
                            },
                        )
                    })
                    .collect()),
                gate: None,
                asked: Mutex::new(0),
            }
        }

        fn gated(name: &'static str, pairs: &[(&str, &str)]) -> (Arc<Self>, mpsc::Sender<()>) {
            let (send, recv) = mpsc::channel();
            let mut fake = Self::plain(name, pairs);
            fake.gate = Some(Mutex::new(recv));
            (Arc::new(fake), send)
        }
    }

    impl Source for Fake {
        fn name(&self) -> &'static str {
            self.name
        }
        fn ask(&self, _: &Path, _: &[String]) -> Result<HashMap<String, Found>, String> {
            *self.asked.lock().unwrap() += 1;
            if let Some(gate) = &self.gate {
                let _ = gate.lock().unwrap().recv();
            }
            self.answer.clone()
        }
    }

    /// Records each command; fails `go get` for paths in `fail`, and tidy
    /// when `tidy_fails`. A failing `go get` scribbles on go.mod first, as
    /// a half-done one might.
    #[derive(Default)]
    struct FakeGo {
        ran: Mutex<Vec<(PathBuf, String)>>,
        fail: Vec<String>,
        tidy_fails: bool,
    }

    impl GoRunner for FakeGo {
        fn run(&self, dir: &Path, args: &[&str]) -> Result<String, String> {
            self.ran
                .lock()
                .unwrap()
                .push((dir.to_path_buf(), args.join(" ")));
            match args {
                ["get", what] => {
                    let path = what.split('@').next().unwrap();
                    if self.fail.iter().any(|f| f == path) {
                        std::fs::write(dir.join("go.mod"), "broken").unwrap();
                        return Err(format!("go: {path}: no matching versions"));
                    }
                    Ok(String::new())
                }
                ["mod", "tidy"] if self.tidy_fails => Err("tidy: build failed".into()),
                _ => Ok(String::new()),
            }
        }
    }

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
        until(&mut m, |m| m.report(&dir).is_some_and(|r| !r.updates.is_empty()));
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
        until(&mut m, |m| m.report(&dir).is_some_and(|r| r.updates.is_empty()));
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
        until(&mut m, |m| m.report(&dir).is_some_and(|r| r.sources.len() == 1));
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
            ["get golang.org/x/text@v0.31.0", "get golang.org/x/sync@v0.18.0", "mod tidy"]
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
        assert_eq!(std::fs::read_to_string(dir.join("go.mod")).unwrap(), GOMOD);
        assert_eq!(
            m.line_state(&dir, "golang.org/x/text"),
            LineState::Failed("go: golang.org/x/text: no matching versions".into())
        );
        assert_eq!(m.line_state(&dir, "golang.org/x/sync"), LineState::Done);
        assert_eq!(go.ran.lock().unwrap().len(), 3, "carried on, then tidy");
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
            vec![(dir.clone(), vec![("golang.org/x/text".into(), "v0.31.0".into())])],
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
                (a.clone(), vec![("golang.org/x/text".into(), "v0.31.0".into())]),
                (b.clone(), vec![("golang.org/x/sync".into(), "v0.18.0".into())]),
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
        assert_eq!(mods, vec![root.join("api/go.mod"), root.join("worker/go.mod")]);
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
}
