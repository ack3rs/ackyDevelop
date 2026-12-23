//! What a window has to tell you: every message is a line in the Activity
//! log (`crate::activity`), with its full text on hover. Nothing pops up in
//! a corner any more; a failure opens the Activity window instead, which
//! closes again by itself (`panels::activity`). Nothing here bounces the
//! Dock icon (Ackers' rule).

use crate::activity::{self, Kind, Tone};

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub title: String,
    /// Detail, such as git's output.
    pub body: String,
    pub error: bool,
}

/// The most messages kept in `said`.
const KEPT: usize = 200;

#[derive(Default)]
pub struct Notices {
    /// Every message, oldest first: the newest few hundred, for tests and
    /// for code that asks what was last said.
    pub said: Vec<Notice>,
    /// A failure since the window last looked: open Activity.
    pub failed: bool,
}

impl Notices {
    pub fn success(&mut self, title: impl Into<String>, body: impl Into<String>) {
        self.success_as(Kind::Info, title, body);
    }

    pub fn error(&mut self, title: impl Into<String>, body: impl Into<String>) {
        self.error_as(Kind::Info, title, body);
    }

    /// A success, logged in Activity with the icon for `kind`.
    pub fn success_as(&mut self, kind: Kind, title: impl Into<String>, body: impl Into<String>) {
        self.say(kind, title.into(), body.into(), false);
    }

    /// A failure, logged in Activity with the icon for `kind`; the window
    /// opens to show it.
    pub fn error_as(&mut self, kind: Kind, title: impl Into<String>, body: impl Into<String>) {
        self.say(kind, title.into(), body.into(), true);
        self.failed = true;
    }

    /// The same as `success_as` (git's successes were once the only ones
    /// kept out of the corner).
    pub fn log_only(&mut self, kind: Kind, title: impl Into<String>, body: impl Into<String>) {
        self.success_as(kind, title, body);
    }

    fn say(&mut self, kind: Kind, title: String, body: String, error: bool) {
        let tone = if error { Tone::Error } else { Tone::Plain };
        activity::add_with_detail(
            kind,
            tone,
            log_line(&title, &body),
            full_text(&title, &body),
        );
        if self.said.len() >= KEPT {
            self.said.remove(0);
        }
        self.said.push(Notice { title, body, error });
    }
}

/// A message as one line of the Activity log: its title, and its body's
/// first line when there is one.
fn log_line(title: &str, body: &str) -> String {
    match body.lines().map(str::trim).find(|l| !l.is_empty()) {
        Some(first) => format!("{title}: {first}"),
        None => title.to_owned(),
    }
}

/// Everything it said, for the line's tooltip and Copy.
fn full_text(title: &str, body: &str) -> String {
    let body = body.trim();
    if body.is_empty() {
        title.to_owned()
    } else {
        format!("{title}\n{body}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_logged_in_one_line_with_the_rest_kept() {
        assert_eq!(log_line("Pushed main", ""), "Pushed main");
        assert_eq!(
            log_line("Commit failed", "\n  nothing to commit\nmore"),
            "Commit failed: nothing to commit"
        );
        assert_eq!(full_text("Pushed main", " "), "Pushed main");
        assert_eq!(
            full_text("Push failed", "To origin\n ! [rejected]\n"),
            "Push failed\nTo origin\n ! [rejected]"
        );
    }

    #[test]
    fn keeps_the_newest_messages_said_and_failures_ask_for_activity() {
        let mut t = Notices::default();
        for i in 0..KEPT + 3 {
            t.success(format!("{i} kept-test"), "");
        }
        assert!(!t.failed, "successes don't open anything");
        t.error("Broke kept-test", "why");
        assert_eq!(t.said.len(), KEPT);
        assert_eq!(t.said[0].title, "4 kept-test");
        assert!(t.failed);
        let line = activity::newest_first()
            .into_iter()
            .find(|e| e.text == "Broke kept-test: why")
            .unwrap();
        assert_eq!(line.detail, "Broke kept-test\nwhy");
        assert_eq!(line.tone, Tone::Error);
    }
}
