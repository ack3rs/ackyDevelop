//! Synchronous completion for the preview. Providers work in character
//! offsets, like the editor. Only the fragment before the caret is replaced.

use std::ops::Range;

use ropey::Rope;

use super::EditorCore;
use super::buffer::is_word_char;
use crate::highlight::Lang;

#[derive(Clone, Debug)]
pub struct Item {
    pub text: String,
    pub signature: Option<String>,
    pub origin: Option<String>,
    pub external: bool,
    pub additional_edits: Vec<(Range<usize>, String)>,
    pub detail: &'static str,
    /// Where it's defined (a CSS class's file, relative to the project),
    /// shown on the right of the list (#44).
    pub location: Option<String>,
}

pub struct Suggestions {
    pub fragment: Range<usize>,
    pub items: Vec<Item>,
}

pub trait CompletionProvider {
    fn complete(&self, text: &Rope, offset: usize, lang: Lang) -> Option<Suggestions>;
}

/// Local sample provider for exercising the editor before project indexing.
pub struct Local;

fn word_part(c: char, lang: Lang) -> bool {
    is_word_char(c) || (c == '-' && matches!(lang, Lang::Css | Lang::Html))
}

impl CompletionProvider for Local {
    fn complete(&self, text: &Rope, offset: usize, lang: Lang) -> Option<Suggestions> {
        let part = |c| word_part(c, lang);
        let mut start = offset;
        let mut chars = text.chars_at(offset);
        while chars.prev().is_some_and(part) {
            start -= 1;
            if offset - start > 80 {
                return None;
            }
        }
        let fragment = start..offset;
        let prefix = text.slice(fragment.clone()).to_string();
        let mut items = Vec::new();
        let mut add = |word: &str, detail| {
            if items.len() < 64
                && word.starts_with(&prefix)
                && word != prefix
                && !items.iter().any(|item: &Item| item.text == word)
            {
                items.push(Item {
                    text: word.to_owned(),
                    detail,
                    signature: None,
                    origin: None,
                    external: false,
                    additional_edits: Vec::new(),
                    location: None,
                });
            }
        };
        let mut group = |detail, words: &str| {
            for word in words.split_whitespace() {
                add(word, detail);
            }
        };
        match lang {
            Lang::Go if start > 0 && text.char(start - 1) == '.' => {
                if start >= 4 && text.slice(start - 4..start) == "fmt." {
                    group("function", "Print Printf Println Sprint Sprintf Sprintln");
                }
            }
            Lang::Go => {
                group(
                    "keyword",
                    "break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var",
                );
                group(
                    "builtin",
                    "append cap close copy len make new panic print println recover",
                );
            }
            Lang::JavaScript => {
                group(
                    "keyword",
                    "async await break case catch class const continue default delete else export extends false finally for function if import let new null return switch this throw true try typeof var while yield",
                );
                group("global", "console");
            }
            Lang::Html | Lang::GoTemplate => group(
                "tag",
                "article aside body button div footer form head header html input label link main nav option script section select span style table textarea title",
            ),
            Lang::Css => group(
                "property",
                "align-items background background-color border border-radius color display flex font-family font-size font-weight gap grid-template-columns height justify-content line-height margin max-width min-width padding position text-align width",
            ),
            Lang::Yaml
            | Lang::Toml
            | Lang::Env
            | Lang::GoMod
            | Lang::Make
            | Lang::Shell
            | Lang::Python
            | Lang::Markdown
            | Lang::MarkdownInline
            | Lang::Plain => {}
        }
        // Bound work per keystroke and skip the word currently being edited.
        let line = text.char_to_line(offset);
        let from = text
            .line_to_char(line.saturating_sub(50))
            .max(offset.saturating_sub(4096));
        let to = text
            .line_to_char((line + 51).min(text.len_lines()))
            .min(offset + 4096);
        let mut end = offset;
        let mut tail = text.chars_at(offset);
        while end < to && tail.next().is_some_and(part) {
            end += 1;
        }
        for range in [from..start, end..to] {
            let mut nearby = text.slice(range.clone()).to_string();
            // Don't suggest fragments cut off at the scan limit.
            if range.start == from && from > 0 && part(text.char(from - 1)) {
                nearby.drain(..nearby.find(|ch| !part(ch)).unwrap_or(nearby.len()));
            }
            if range.end == to && to < text.len_chars() && part(text.char(to)) {
                nearby.truncate(nearby.rfind(|ch| !part(ch)).unwrap_or(0));
            }
            for word in nearby.split(|ch| !part(ch)) {
                if word.len() >= 2 && word.len() <= 80 && word.starts_with(char::is_alphabetic) {
                    add(word, "local");
                }
            }
        }
        (!items.is_empty()).then_some(Suggestions { fragment, items })
    }
}

pub(super) struct Popup {
    pub list: Suggestions,
    pub selected: usize,
    pub pending: bool,
    /// Waiting on gopls: the list shows the last answer, filtered, until
    /// the new one arrives (or nothing, if there was none).
    pub awaiting: bool,
    pub prefix: String,
    version: u64,
    lang: Lang,
}

impl Popup {
    pub fn open(
        core: &EditorCore,
        lang: Lang,
        provider: &dyn CompletionProvider,
        min_prefix: usize,
    ) -> Option<Self> {
        let caret = core.primary();
        if core.selections.len() != 1 || !caret.is_empty() {
            return None;
        }
        let text = core.buffer.rope();
        // Most keystrokes do not need to query a provider.
        let start = caret.head.checked_sub(min_prefix)?;
        if !text
            .slice(start..caret.head)
            .chars()
            .all(|c| word_part(c, lang))
        {
            return None;
        }
        let list = provider.complete(text, caret.head, lang)?;
        if list.items.is_empty() || list.fragment.end != caret.head || list.fragment.start > start {
            return None;
        }
        Some(Self {
            list,
            selected: 0,
            pending: false,
            awaiting: false,
            prefix: String::new(),
            version: core.buffer.version(),
            lang,
        })
    }

    /// A list from a context provider (markup, gopls): opens when the
    /// fragment is at least `min_prefix` long (one character is enough
    /// once something has been typed).
    pub fn from(
        core: &EditorCore,
        lang: Lang,
        list: Suggestions,
        min_prefix: usize,
    ) -> Option<Self> {
        let caret = core.primary();
        if core.selections.len() != 1
            || !caret.is_empty()
            || list.items.is_empty()
            || list.fragment.end != caret.head
            || list.fragment.len() < min_prefix.min(1)
        {
            return None;
        }
        Some(Self {
            prefix: core.buffer.slice(list.fragment.clone()),
            list,
            selected: 0,
            pending: false,
            awaiting: false,
            version: core.buffer.version(),
            lang,
        })
    }

    pub fn package(
        core: &EditorCore,
        fragment: Range<usize>,
        items: Vec<Item>,
        pending: bool,
    ) -> Option<Self> {
        if items.is_empty() {
            return None;
        }
        Some(Self {
            prefix: core.buffer.slice(fragment.clone()),
            list: Suggestions { fragment, items },
            selected: 0,
            version: core.buffer.version(),
            lang: Lang::Go,
            pending,
            awaiting: false,
        })
    }

    /// Waiting on gopls for `fragment`: show `stale` (the last list,
    /// filtered to what's typed now) meanwhile.
    pub fn waiting(core: &EditorCore, fragment: Range<usize>, stale: Vec<Item>) -> Self {
        Self {
            prefix: core.buffer.slice(fragment.clone()),
            list: Suggestions {
                fragment,
                items: stale,
            },
            selected: 0,
            version: core.buffer.version(),
            lang: Lang::Go,
            pending: false,
            awaiting: true,
        }
    }

    pub fn lang_is_go(&self) -> bool {
        self.lang == Lang::Go
    }

    pub fn valid(&self, core: &EditorCore, lang: Lang) -> bool {
        self.version == core.buffer.version()
            && self.lang == lang
            && core.selections.len() == 1
            && core.primary().is_empty()
            && core.primary().head == self.list.fragment.end
    }

    pub fn step(&mut self, down: bool) {
        let n = self.list.items.len();
        self.selected = (self.selected + if down { 1 } else { n - 1 }) % n;
    }

    pub fn accept(self, core: &mut EditorCore, lang: Lang) -> bool {
        if self.pending || self.list.items.is_empty() || !self.valid(core, lang) {
            return false;
        }
        let text = &self.list.items[self.selected].text;
        let mut edits = self.list.items[self.selected].additional_edits.clone();
        edits.sort_by_key(|(range, _)| range.start);
        let primary = self.list.fragment;
        if edits.iter().any(|(r, _)| {
            r.start > r.end
                || r.end > core.buffer.len_chars()
                || !(r.end <= primary.start || r.start >= primary.end)
        }) || edits.windows(2).any(|w| w[0].0.end > w[1].0.start)
        {
            return false;
        }
        let index = edits.partition_point(|(r, _)| r.end <= primary.start);
        edits.insert(index, (primary, text.clone()));
        core.replace_ranges(&edits, Some(index));
        true
    }
}
