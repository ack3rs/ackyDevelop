//! Code folding (#28): which lines can fold (from the syntax trees), which
//! are folded, and keeping folds in place as the text changes.
//!
//! A region starts on its header line, which stays visible, and hides the
//! lines below it. Bracketed regions (`{ … }`, `( … )`, `<div> … </div>`)
//! hide their closing line too when it holds nothing else, and draw it
//! after a `…` placeholder, GoLand style: `func main() {…}`. When the
//! closing line has more on it (`} else {`), it stays visible. Content
//! regions (Markdown sections, YAML and TOML blocks) hide everything after
//! the header.
//!
//! The editor's layout skips hidden lines, so movement, drawing, hit
//! testing and screen readers only ever see visible rows.

use std::ops::Range;

use ropey::Rope;
use tree_sitter::{Node, Tree};

use crate::highlight::Lang;

/// A foldable region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    /// The header line (0-based), which stays visible.
    pub line: usize,
    /// Lines hidden when folded (`line + 1..`).
    pub hide: Range<usize>,
    /// The last hidden line is a closing line (`}`, `)`, `</div>`) drawn
    /// after the placeholder.
    pub tail: bool,
}

/// Node kinds that fold, per language: (kind, bracketed).
fn kinds(lang: Lang) -> &'static [(&'static str, bool)] {
    match lang {
        Lang::Go => &[
            ("block", true),
            ("import_spec_list", true),
            ("field_declaration_list", true),
            ("interface_type", true),
            ("literal_value", true),
            ("var_declaration", true),
            ("const_declaration", true),
            ("type_declaration", true),
            ("expression_switch_statement", true),
            ("type_switch_statement", true),
            ("select_statement", true),
            ("raw_string_literal", true),
            ("comment", true),
        ],
        Lang::Html | Lang::GoTemplate => &[
            ("element", true),
            ("script_element", true),
            ("style_element", true),
            ("comment", true),
        ],
        Lang::Css => &[("block", true), ("comment", true)],
        Lang::JavaScript => &[
            ("statement_block", true),
            ("class_body", true),
            ("object", true),
            ("array", true),
            ("switch_body", true),
            ("template_string", true),
            ("comment", true),
        ],
        Lang::Markdown => &[("section", false), ("fenced_code_block", true)],
        Lang::Yaml => &[
            ("block_mapping_pair", false),
            ("block_sequence_item", false),
        ],
        Lang::Toml => &[("table", false), ("table_array_element", false)],
        Lang::Env
        | Lang::GoMod
        | Lang::Make
        | Lang::Shell
        | Lang::Python
        | Lang::MarkdownInline
        | Lang::Plain => &[],
    }
}

/// Every foldable region in `tree`, sorted by header line; one per header
/// line (the outermost).
pub fn regions(tree: &Tree, rope: &Rope, lang: Lang) -> Vec<Region> {
    let kinds = kinds(lang);
    if kinds.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(Region, usize)> = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        let start = node.start_position().row;
        let end = node.end_position();
        // Nodes on one line can't fold, and neither can anything in them.
        if end.row <= start {
            continue;
        }
        if let Some((_, bracketed)) = kinds.iter().find(|(k, _)| *k == node.kind())
            && let Some(region) = region_of(node, rope, *bracketed)
        {
            found.push((region, end.row));
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            stack.push(child);
        }
    }
    // Outermost per header line: the one reaching furthest.
    found.sort_by_key(|(r, end)| (r.line, std::cmp::Reverse(*end)));
    found.dedup_by_key(|(r, _)| r.line);
    let mut out: Vec<Region> = found.into_iter().map(|(r, _)| r).collect();
    // A closing line that opens another region (`} else {`) stays visible.
    let headers: Vec<usize> = out.iter().map(|r| r.line).collect();
    for r in &mut out {
        if r.tail && headers.binary_search(&(r.hide.end - 1)).is_ok() {
            r.tail = false;
            r.hide.end -= 1;
        }
    }
    out.retain(|r| !r.hide.is_empty());
    out
}

fn region_of(node: Node, rope: &Rope, bracketed: bool) -> Option<Region> {
    let line = node.start_position().row;
    let end = node.end_position();
    if !bracketed || end.column == 0 {
        // Content regions: everything after the header, up to the last
        // line with any of the node on it.
        let last = if end.column == 0 {
            end.row - 1
        } else {
            end.row
        };
        return Some(Region {
            line,
            hide: line + 1..last + 1,
            tail: false,
        });
    }
    // Bracketed: the closing line folds in when nothing else follows the
    // node there but punctuation.
    let text = rope.get_line(end.row)?.to_string();
    let after = text.get(end.column..).unwrap_or_default();
    let only_punctuation = after
        .trim_end_matches(['\n', '\r'])
        .chars()
        .all(|c| c.is_whitespace() || ",;)]}".contains(c));
    Some(if only_punctuation {
        Region {
            line,
            hide: line + 1..end.row + 1,
            tail: true,
        }
    } else {
        Region {
            line,
            hide: line + 1..end.row,
            tail: false,
        }
    })
}

/// The folded regions of one document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folds {
    /// Sorted by header line.
    folded: Vec<Region>,
    /// Bumped on every change, so the layout knows to recompute.
    pub version: u64,
}

impl Folds {
    pub fn is_empty(&self) -> bool {
        self.folded.is_empty()
    }

    /// The fold whose header is `line`.
    pub fn at(&self, line: usize) -> Option<&Region> {
        self.folded.iter().find(|r| r.line == line)
    }

    pub fn fold(&mut self, region: Region) {
        if self.at(region.line).is_none() {
            let at = self.folded.partition_point(|r| r.line < region.line);
            self.folded.insert(at, region);
            self.version += 1;
        }
    }

    /// Unfold the fold with header `line`. True if there was one.
    pub fn unfold(&mut self, line: usize) -> bool {
        let before = self.folded.len();
        self.folded.retain(|r| r.line != line);
        let changed = self.folded.len() != before;
        if changed {
            self.version += 1;
        }
        changed
    }

    pub fn clear(&mut self) {
        if !self.folded.is_empty() {
            self.folded.clear();
            self.version += 1;
        }
    }

    /// Unfold every fold hiding `line`, so it can be seen. True if any.
    pub fn reveal(&mut self, line: usize) -> bool {
        let before = self.folded.len();
        self.folded.retain(|r| !r.hide.contains(&line));
        let changed = self.folded.len() != before;
        if changed {
            self.version += 1;
        }
        changed
    }

    /// The fold hiding `line`, if any (the outermost).
    pub fn hiding(&self, line: usize) -> Option<&Region> {
        self.folded.iter().find(|r| r.hide.contains(&line))
    }

    /// Hidden line ranges, merged (nested folds hide inside their parent).
    pub fn hidden_lines(&self) -> Vec<Range<usize>> {
        let mut out: Vec<Range<usize>> = Vec::new();
        for r in &self.folded {
            match out.last_mut() {
                Some(last) if r.hide.start <= last.end => last.end = last.end.max(r.hide.end),
                _ => out.push(r.hide.clone()),
            }
        }
        out
    }

    /// Keep folds in place across an edit that replaced lines
    /// `first..=last` (old numbering) and moved later lines by `delta`.
    /// Folds above it move; folds below stay; a fold whose hidden lines
    /// (or header, when lines are added or removed) the edit touches
    /// unfolds.
    pub fn edited(&mut self, first: usize, last: usize, delta: isize) {
        let before = self.folded.clone();
        self.folded.retain_mut(|r| {
            if last < r.line {
                r.line = r.line.strict_add_signed(delta);
                r.hide = r.hide.start.strict_add_signed(delta)..r.hide.end.strict_add_signed(delta);
                true
            } else if first >= r.hide.end {
                true
            } else {
                // Typing on the header line alone keeps the fold.
                first == r.line && last == r.line && delta == 0
            }
        });
        if self.folded != before {
            self.version += 1;
        }
    }

    /// Header lines, for saving.
    pub fn headers(&self) -> Vec<usize> {
        self.folded.iter().map(|r| r.line).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(lang: Lang, text: &str) -> (Tree, Rope) {
        let config = crate::highlight::configuration(lang).unwrap();
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&config.language).unwrap();
        (parser.parse(text, None).unwrap(), Rope::from_str(text))
    }

    fn regions_of(lang: Lang, text: &str) -> Vec<(usize, Range<usize>, bool)> {
        let (tree, rope) = parse(lang, text);
        regions(&tree, &rope, lang)
            .into_iter()
            .map(|r| (r.line, r.hide, r.tail))
            .collect()
    }

    #[test]
    fn go_functions_imports_structs_and_literals_fold() {
        let text = "\
package main

import (
\t\"fmt\"
\t\"os\"
)

type T struct {
\tA int
}

func main() {
\tm := map[string]int{
\t\t\"a\": 1,
\t}
\tif x {
\t\tfmt.Println()
\t} else {
\t\tos.Exit(1)
\t}
}
";
        assert_eq!(
            regions_of(Lang::Go, text),
            [
                (2, 3..6, true),     // import ( … )
                (7, 8..10, true),    // struct { … }
                (11, 12..21, true),  // func main() { … }
                (12, 13..15, true),  // map literal, closing `}` hidden
                (15, 16..17, false), // if { … } else: `} else {` stays
                (17, 18..20, true),  // else { … }
            ]
        );
    }

    #[test]
    fn html_elements_and_markdown_sections_fold() {
        let html = "<ul>\n  <li>a</li>\n  <li>b</li>\n</ul>\n<p>one line</p>\n";
        assert_eq!(regions_of(Lang::Html, html), [(0, 1..4, true)]);
        let md = "# One\n\ntext\n\n## Two\n\nmore\n";
        let r = regions_of(Lang::Markdown, md);
        assert!(r.contains(&(0, 1..7, false)), "{r:?}");
        assert!(r.contains(&(4, 5..7, false)), "{r:?}");
    }

    fn region(line: usize, hide: Range<usize>) -> Region {
        Region {
            line,
            hide,
            tail: true,
        }
    }

    #[test]
    fn folds_follow_edits_and_unfold_when_touched() {
        let mut f = Folds::default();
        f.fold(region(5, 6..9));
        f.fold(region(20, 21..23));
        // Two lines added above both: they move.
        f.edited(1, 1, 2);
        assert_eq!(f.headers(), [7, 22]);
        // Typing on a header keeps it; lines added between folds move
        // only the later one.
        f.edited(7, 7, 0);
        f.edited(15, 15, 3);
        assert_eq!(f.headers(), [7, 25]);
        // Editing a hidden line unfolds that fold only.
        f.edited(9, 9, 0);
        assert_eq!(f.headers(), [25]);
        // A new line from the header unfolds it too.
        f.edited(25, 25, 1);
        assert!(f.is_empty());
    }

    #[test]
    fn nested_folds_merge_and_reveal_unfolds_what_hides_a_line() {
        let mut f = Folds::default();
        f.fold(region(0, 1..10));
        f.fold(region(2, 3..5));
        f.fold(region(12, 13..14));
        assert_eq!(f.hidden_lines(), [1..10, 13..14]);
        assert_eq!(f.hiding(4).map(|r| r.line), Some(0), "outermost");
        assert!(f.reveal(4));
        assert_eq!(f.headers(), [12]);
        assert!(!f.reveal(11));
    }
}
