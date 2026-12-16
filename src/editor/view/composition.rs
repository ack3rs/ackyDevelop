//! IME composition (#18): the provisional text an input method shows while
//! the user is composing (Japanese, Chinese, ⌥e accents…). It lives only in
//! the view, never in the document, so cancelling leaves the text, the
//! selection, the dirty flag and undo history untouched. It is drawn inline
//! at the main caret; the document changes only on `ImeEvent::Commit`.

use std::ops::Range;

use crate::editor::buffer::visual_width;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preedit {
    pub text: String,
    /// The part the IME is converting now, in chars (drawn with a thicker
    /// underline). `None` means the whole text.
    pub active: Option<Range<usize>>,
}

impl Preedit {
    /// From an `ImeEvent::Preedit`; empty text means composition ended.
    pub fn new(text: &str, active: Option<Range<usize>>) -> Option<Self> {
        (!text.is_empty()).then(|| Self {
            text: text.to_owned(),
            active,
        })
    }

    /// Screen cells the whole composition takes.
    pub fn cells(&self, tab: usize) -> usize {
        visual_width(self.text.chars(), tab)
    }

    /// Screen cells from the start of the composition to its caret (the
    /// end of the active part, or the end of the text).
    pub fn caret_cells(&self, tab: usize) -> usize {
        let end = self
            .active
            .as_ref()
            .map_or(self.text.chars().count(), |r| r.end);
        visual_width(self.text.chars().take(end), tab)
    }

    /// Cells before and after the active part, for its underline.
    pub fn active_cells(&self, tab: usize) -> Range<usize> {
        let Some(r) = &self.active else {
            return 0..self.cells(tab);
        };
        let start = visual_width(self.text.chars().take(r.start), tab);
        start..visual_width(self.text.chars().take(r.end), tab)
    }
}
