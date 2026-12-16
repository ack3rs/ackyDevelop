//! Undo and redo. Each user action is one transaction of edits plus the
//! selections before and after. Typing merges into one step until a pause,
//! a newline, a cursor jump, or the start of a new word.

use std::time::{Duration, Instant};

use super::buffer::Edit;
use super::selection::Selection;

/// Typing more than this long after the last keystroke starts a new step.
const MERGE_WINDOW: Duration = Duration::from_millis(1000);

/// What kind of change a transaction was, for merging.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Typed text (merges with more typing).
    Insert,
    /// Backspace / delete (merges with more of the same).
    Delete,
    /// Anything else: paste, cut, indent, newline… never merges.
    Other,
}

#[derive(Clone, Debug)]
pub struct Transaction {
    /// Edits as applied, in order.
    pub forward: Vec<Edit>,
    /// Edits that undo them, in the order to apply (reverse of forward).
    pub inverse: Vec<Edit>,
    pub before: Vec<Selection>,
    pub after: Vec<Selection>,
    kind: Kind,
    at: Instant,
    /// Set when the next change must not merge into this one.
    sealed: bool,
}

#[derive(Debug, Default)]
pub struct History {
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
    /// Counts transactions ever committed; ids mark save points.
    next_id: u64,
    /// Id of the transaction on top of the undo stack (0 = none).
    ids: Vec<u64>,
    redo_ids: Vec<u64>,
    /// The top-of-undo id when the file was last saved.
    saved_at: Option<u64>,
}

impl History {
    /// Record a change. `forward` and `inverse` come from applying edits.
    pub fn record(
        &mut self,
        kind: Kind,
        forward: Vec<Edit>,
        inverse: Vec<Edit>,
        before: Vec<Selection>,
        after: Vec<Selection>,
        word_break: bool,
    ) {
        let now = Instant::now();
        self.redo.clear();
        self.redo_ids.clear();
        if let Some(last) = self.undo.last_mut()
            && kind != Kind::Other
            && last.kind == kind
            && !last.sealed
            && !word_break
            && now.duration_since(last.at) < MERGE_WINDOW
            && last.after == before
            && self.saved_at != self.ids.last().copied()
        {
            last.forward.extend(forward);
            let mut inv = inverse;
            inv.append(&mut last.inverse);
            last.inverse = inv;
            last.after = after;
            last.at = now;
            return;
        }
        self.next_id += 1;
        self.ids.push(self.next_id);
        self.undo.push(Transaction {
            forward,
            inverse,
            before,
            after,
            kind,
            at: now,
            sealed: false,
        });
    }

    /// Stop the current step merging with whatever comes next (cursor moved).
    pub fn seal(&mut self) {
        if let Some(last) = self.undo.last_mut() {
            last.sealed = true;
        }
    }

    /// The step to undo; the caller applies `inverse` and restores `before`.
    pub fn undo(&mut self) -> Option<Transaction> {
        let t = self.undo.pop()?;
        let id = self.ids.pop().unwrap_or(0);
        self.redo.push(t.clone());
        self.redo_ids.push(id);
        Some(t)
    }

    /// The step to redo; the caller applies `forward` and restores `after`.
    pub fn redo(&mut self) -> Option<Transaction> {
        let mut t = self.redo.pop()?;
        let id = self.redo_ids.pop().unwrap_or(0);
        t.sealed = true;
        self.undo.push(t.clone());
        self.ids.push(id);
        Some(t)
    }

    #[allow(dead_code, reason = "for Edit menu enabling (F8)")]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    #[allow(dead_code, reason = "for Edit menu enabling (F8)")]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Remember the current state as saved.
    pub fn mark_saved(&mut self) {
        self.saved_at = Some(self.ids.last().copied().unwrap_or(0));
        self.seal();
    }

    /// True if undo/redo has moved away from the last save.
    pub fn is_dirty(&self) -> bool {
        self.saved_at != Some(self.ids.last().copied().unwrap_or(0))
    }
}
