//! The Activity log: what the editor did by itself, one line each (a time,
//! an icon for the kind of action, a description), so a file that changes
//! under you or a tool that fails quietly can always be traced. Shown in the
//! floating Activity window (`panels::activity`), opened from the status bar.
//!
//! Kept in memory only, for the whole app (every window adds to one log),
//! and gone when the app quits. Never file contents or secrets: just what
//! happened, to which file.

use std::collections::VecDeque;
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
}

#[derive(Default)]
struct Log {
    /// Oldest first.
    entries: VecDeque<Entry>,
    /// The worst tone added since the window was last looked at.
    unread: Option<Tone>,
}

static LOG: Mutex<Log> = Mutex::new(Log {
    entries: VecDeque::new(),
    unread: None,
});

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
    };
    with(|log| {
        if log.entries.len() >= KEPT {
            log.entries.pop_front();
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

/// Every line, newest first.
pub fn newest_first() -> Vec<Entry> {
    with(|log| log.entries.iter().rev().cloned().collect())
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
