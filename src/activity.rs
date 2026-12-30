//! The Activity log: what the editor did by itself, one line each (a time,
//! an icon for the kind of action, a description), so a file that changes
//! under you or a tool that fails quietly can always be traced. Shown in the
//! floating Activity window (`panels::activity`), opened from the status bar.
//!
//! Kept in memory only, for the whole app (every window adds to one log),
//! and gone when the app quits. Never file contents or secrets: just what
//! happened, to which file.
//!
//! Each line records the project it came from (#44): the app sets the
//! project with [`scope`] while it works on a window, so a line added then,
//! on that thread, carries it. Lines from background threads have none.

use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};
use std::sync::Mutex;

/// The most lines kept; the oldest go first.
pub const KEPT: usize = 1000;

/// What kind of action, for its icon and colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Save,
    /// A file reloaded because it changed on disk.
    Reload,
    Plugin,
    Git,
    /// A call from an AI assistant over MCP.
    Mcp,
    /// AI Prompts and code suggestions.
    Ai,
    /// gopls and the other language tools.
    Language,
    /// Something the editor fixed or changed for you (YAML fixes).
    Fix,
    Info,
}

/// How much it needs you.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tone {
    Plain,
    /// Worth a look: a plugin rewrote most of a file.
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Local time, "14:02:11".
    pub time: String,
    pub kind: Kind,
    pub tone: Tone,
    pub text: String,
    /// Everything there is to say, when more than the line (git's output):
    /// shown on hover and copied. Otherwise the line itself.
    pub detail: String,
    /// The project whose window it came from, if any.
    pub project: Option<String>,
}

#[derive(Default)]
struct Log {
    /// Oldest first.
    entries: VecDeque<Entry>,
    /// The worst tone added since the window was last looked at.
    unread: Option<Tone>,
    /// Every project a line has come from since the last Clear.
    projects: BTreeSet<String>,
}

static LOG: Mutex<Log> = Mutex::new(Log {
    entries: VecDeque::new(),
    unread: None,
    projects: BTreeSet::new(),
});

thread_local! {
    /// The project lines added on this thread belong to, while in [`scope`].
    static PROJECT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Lines added on this thread belong to `project` until this is dropped;
/// then it's as it was.
#[must_use]
pub struct Scope(Option<String>);

impl Drop for Scope {
    fn drop(&mut self) {
        let before = self.0.take();
        PROJECT.with(|p| *p.borrow_mut() = before);
    }
}

/// Tag the lines added on this thread with `project` (None: no project).
pub fn scope(project: Option<String>) -> Scope {
    Scope(PROJECT.with(|p| p.replace(project)))
}

fn with<R>(f: impl FnOnce(&mut Log) -> R) -> R {
    let mut log = LOG.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut log)
}

/// Add a line. `text` is one line: anything after a newline is dropped.
pub fn add(kind: Kind, tone: Tone, text: impl AsRef<str>) {
    let text = text.as_ref().lines().next().unwrap_or("").trim().to_owned();
    add_with_detail(kind, tone, text.clone(), text);
}

/// Add a line with more to say on hover (`detail`, any number of lines).
pub fn add_with_detail(kind: Kind, tone: Tone, text: impl AsRef<str>, detail: impl Into<String>) {
    let text = text.as_ref().lines().next().unwrap_or("").trim().to_owned();
    if text.is_empty() {
        return;
    }
    let entry = Entry {
        time: clock(now()),
        kind,
        tone,
        text,
        detail: detail.into(),
        project: PROJECT.with(|p| p.borrow().clone()),
    };
    with(|log| {
        if log.entries.len() >= KEPT {
            log.entries.pop_front();
        }
        if let Some(project) = &entry.project
            && !log.projects.contains(project)
        {
            log.projects.insert(project.clone());
        }
        log.entries.push_back(entry);
        if tone > Tone::Plain {
            log.unread = log.unread.max(Some(tone));
        }
    });
}

pub fn note(kind: Kind, text: impl AsRef<str>) {
    add(kind, Tone::Plain, text);
}

pub fn warn(kind: Kind, text: impl AsRef<str>) {
    add(kind, Tone::Warning, text);
}

pub fn error(kind: Kind, text: impl AsRef<str>) {
    add(kind, Tone::Error, text);
}

/// Every line, newest first (tests; the window reads [`rows`]).
#[cfg(test)]
pub fn newest_first() -> Vec<Entry> {
    with(|log| log.entries.iter().rev().cloned().collect())
}

/// Only the lines in `rows`, counted newest first: what's on screen, so
/// the window doesn't copy the whole log every frame.
pub fn rows(rows: std::ops::Range<usize>) -> Vec<Entry> {
    with(|log| newest_rows(&log.entries, rows))
}

/// `rows` of `entries` (oldest first), counted from the newest.
fn newest_rows(entries: &VecDeque<Entry>, rows: std::ops::Range<usize>) -> Vec<Entry> {
    entries
        .iter()
        .rev()
        .skip(rows.start)
        .take(rows.len())
        .cloned()
        .collect()
}

/// Lines have come from more than one project: worth saying which.
pub fn many_projects() -> bool {
    with(|log| log.projects.len() > 1)
}

pub fn newest() -> Option<Entry> {
    with(|log| log.entries.back().cloned())
}

pub fn len() -> usize {
    with(|log| log.entries.len())
}

pub fn clear() {
    with(|log| {
        log.entries.clear();
        log.unread = None;
        log.projects.clear();
    });
}

/// A warning or error not yet seen in the window.
pub fn unread() -> Option<Tone> {
    with(|log| log.unread)
}

/// The window is open: everything in it has been seen.
pub fn mark_read() {
    with(|log| log.unread = None);
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// "14:02:11", in this Mac's time zone.
fn clock(secs: i64) -> String {
    let day = (secs + utc_offset(secs)).rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", day / 3600, day / 60 % 60, day % 60)
}

/// Seconds east of UTC at `secs`, daylight saving included.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn utc_offset(secs: i64) -> i64 {
    let t = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r only writes to `tm`, which we own.
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return 0;
    }
    tm.tm_gmtoff
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn utc_offset(_secs: i64) -> i64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The log is shared by the whole app, and tests run side by side, so
    /// each test finds its own lines by a word only it uses.
    fn mine(word: &str) -> Vec<Entry> {
        newest_first()
            .into_iter()
            .filter(|e| e.text.contains(word))
            .collect()
    }

    #[test]
    fn newest_first_one_line_each() {
        note(Kind::Save, "Saved zebra-1.go");
        warn(Kind::Plugin, "zebra-2 rewrote a.yaml\nand more");
        note(Kind::Info, "  \n");
        let got: Vec<_> = mine("zebra").iter().map(|e| e.text.clone()).collect();
        assert_eq!(got, ["zebra-2 rewrote a.yaml", "Saved zebra-1.go"]);
        assert_eq!(mine("zebra-2")[0].tone, Tone::Warning);
        assert_eq!(mine("zebra-1")[0].time.len(), "14:02:11".len());
    }

    #[test]
    fn lines_carry_the_project_they_were_added_in() {
        {
            let _outer = scope(Some("yak-shop".into()));
            note(Kind::Save, "Saved yak-1.go");
            {
                let _inner = scope(Some("yak-farm".into()));
                note(Kind::Save, "Saved yak-2.go");
            }
            note(Kind::Save, "Saved yak-3.go");
        }
        note(Kind::Info, "yak-4 from no project");
        let got: Vec<_> = mine("yak").into_iter().map(|e| e.project).collect();
        let s = |p: &str| Some(p.to_owned());
        assert_eq!(got, [None, s("yak-shop"), s("yak-farm"), s("yak-shop")]);
        assert!(many_projects());
    }

    #[test]
    fn rows_copies_only_the_lines_asked_for() {
        let entry = |i: usize| Entry {
            time: String::new(),
            kind: Kind::Info,
            tone: Tone::Plain,
            text: i.to_string(),
            detail: String::new(),
            project: None,
        };
        let entries: VecDeque<Entry> = (0..5).map(entry).collect();
        let texts = |rows: std::ops::Range<usize>| -> Vec<String> {
            newest_rows(&entries, rows)
                .into_iter()
                .map(|e| e.text)
                .collect()
        };
        assert_eq!(texts(0..2), ["4", "3"]);
        assert_eq!(texts(3..9), ["1", "0"]);
        assert!(texts(7..9).is_empty());
    }

    #[test]
    fn clocks_read_hours_minutes_seconds() {
        // Whatever the time zone, the shape and range hold.
        let t = clock(1_700_000_000);
        let parts: Vec<u32> = t.split(':').map(|p| p.parse().unwrap()).collect();
        assert_eq!(parts.len(), 3);
        assert!(parts[0] < 24 && parts[1] < 60 && parts[2] < 60, "{t}");
        assert_eq!(
            clock(0).len(),
            8,
            "zero-padded: {}",
            clock(0) // 00:00:00 in UTC
        );
    }
}
