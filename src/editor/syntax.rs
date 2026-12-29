//! Per-tab Tree-sitter state. Edits update coordinates immediately, parsing
//! waits until drawing, and queries cover only the rows being painted.

use std::collections::HashMap;
use std::ops::Range;

use ropey::Rope;
use tree_sitter::{InputEdit, Node, Parser, Point, QueryCursor, StreamingIterator, Tree};
use tree_sitter_highlight::HighlightConfiguration;

use super::buffer::{Buffer, Edit};
use super::decorations;
use crate::highlight::{self, Lang};

type Span = (Range<usize>, Option<usize>);
type Injections = HashMap<(Lang, tree_sitter::Range), Tree>;

#[derive(Default)]
pub(super) struct Syntax {
    parser: Parser,
    cursor: QueryCursor,
    tree: Option<Tree>,
    injections: Injections,
    key: Option<(u64, Lang, Range<usize>)>,
    spans: Vec<Span>,
    pub(super) errors: Vec<Range<usize>>,
    /// Tokens laid over the grammar for the whole buffer, by buffer version
    /// and language (`Lang::has_templates`; `set_text` resets this struct).
    template: Option<((u64, Lang), Vec<Span>)>,
    /// Makefile tokens for the whole buffer, by buffer version.
    make: Option<(u64, Vec<Span>)>,
    /// Foldable regions (#28) for (buffer version, language).
    folds: Option<(u64, Lang, Vec<super::folding::Region>)>,
}

/// Node kinds of named functions and methods (not func literals).
fn function_kinds(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::Go => &["function_declaration", "method_declaration"],
        Lang::JavaScript => &[
            "function_declaration",
            "generator_function_declaration",
            "method_definition",
        ],
        Lang::Python | Lang::Shell => &["function_definition"],
        _ => &[],
    }
}

impl Syntax {
    /// Resolve the receiver in real Go import declarations. Calls arrive
    /// after editing, so refresh the tree before inspecting the selector.
    pub fn imported_package(&mut self, buf: &Buffer, dot: usize, receiver: &str) -> Option<String> {
        let rope = buf.rope();
        let byte = rope.char_to_byte(dot);
        self.update(buf, Lang::Go, byte..byte + 1);
        let root = self.tree.as_ref()?.root_node();
        let mut node = root.descendant_for_byte_range(byte, byte + 1)?;
        loop {
            if matches!(
                node.kind(),
                "comment" | "interpreted_string_literal" | "raw_string_literal" | "rune_literal"
            ) {
                return None;
            }
            let Some(parent) = node.parent() else { break };
            node = parent;
        }
        fn find(node: Node, rope: &Rope, receiver: &str) -> Option<String> {
            if node.kind() == "import_spec" {
                let literal = rope
                    .byte_slice(node.child_by_field_name("path")?.byte_range())
                    .to_string();
                let path = literal.trim_matches(['\"', '`']);
                if path.is_empty()
                    || path.starts_with(['-', '.', '/'])
                    || path.contains("..")
                    || !path
                        .chars()
                        .all(|c| c.is_alphanumeric() || "/.-_~".contains(c))
                {
                    return None;
                }
                let alias = node
                    .child_by_field_name("name")
                    .map(|n| rope.byte_slice(n.byte_range()).to_string());
                return (alias.as_deref().unwrap_or(path.rsplit('/').next()?) == receiver)
                    .then(|| path.to_owned());
            }
            if !matches!(
                node.kind(),
                "source_file" | "import_declaration" | "import_spec_list"
            ) {
                return None;
            }
            node.named_children(&mut node.walk())
                .find_map(|n| find(n, rope, receiver))
        }
        find(root, rope, receiver)
    }

    /// In a page, the language of `line` if it's in a script or a style.
    pub fn embedded(&mut self, buf: &Buffer, line: usize) -> Option<Lang> {
        let rope = buf.rope();
        let text = rope.line(line);
        let first = text.chars().position(|c| !c.is_whitespace())?;
        let byte = rope.char_to_byte(rope.line_to_char(line) + first);
        self.update(buf, Lang::Html, byte..byte + 1);
        let root = self.tree.as_ref()?.root_node();
        let node = root.descendant_for_byte_range(byte, byte + 1)?;
        match (node.kind(), node.parent()?.kind()) {
            ("raw_text", "script_element") => Some(Lang::JavaScript),
            ("raw_text", "style_element") => Some(Lang::Css),
            _ => None,
        }
    }

    /// Foldable regions for the current text. Parses first only if the
    /// tree is out of date (the view usually just did).
    pub fn fold_regions(&mut self, buf: &Buffer, lang: Lang) -> &[super::folding::Region] {
        let key = (buf.version(), lang);
        if self.folds.as_ref().map(|(v, l, _)| (*v, *l)) != Some(key) {
            if self.key.as_ref().map(|(v, l, _)| (*v, *l)) != Some(key) {
                self.update(buf, lang, 0..0);
            }
            let regions = self
                .tree
                .as_ref()
                .map(|t| super::folding::regions(t, buf.rope(), lang))
                .unwrap_or_default();
            self.folds = Some((key.0, key.1, regions));
        }
        self.folds.as_ref().map_or(&[], |(_, _, r)| r.as_slice())
    }

    /// The line each named function's or method's body starts on (where
    /// its fold starts). Call after `fold_regions`, which parses.
    pub fn function_body_lines(&self, lang: Lang) -> Vec<usize> {
        let kinds = function_kinds(lang);
        let Some(tree) = &self.tree else {
            return Vec::new();
        };
        let mut lines = Vec::new();
        let mut stack = vec![tree.root_node()];
        while let Some(node) = stack.pop() {
            if kinds.contains(&node.kind())
                && let Some(body) = node.child_by_field_name("body")
            {
                lines.push(body.start_position().row);
            }
            let mut cursor = node.walk();
            stack.extend(node.children(&mut cursor));
        }
        lines.sort_unstable();
        lines
    }

    /// The named function or method around char `at`, in chars: the
    /// outermost one, so a func literal inside a method gives the method.
    pub fn function_at(&mut self, buf: &Buffer, lang: Lang, at: usize) -> Option<Range<usize>> {
        let kinds = function_kinds(lang);
        if kinds.is_empty() {
            return None;
        }
        let rope = buf.rope();
        let byte = rope.char_to_byte(at.min(rope.len_chars()));
        self.update(buf, lang, byte..byte + 1);
        let root = self.tree.as_ref()?.root_node();
        let mut node = Some(root.descendant_for_byte_range(byte, byte)?);
        let mut found = None;
        while let Some(n) = node {
            if kinds.contains(&n.kind()) {
                found = Some(n.byte_range());
            }
            node = n.parent();
        }
        let range = found?;
        Some(rope.byte_to_char(range.start)..rope.byte_to_char(range.end))
    }

    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    pub fn edit(&mut self, rope: &Rope, edit: &Edit) {
        let Some(tree) = &mut self.tree else { return };
        // Ropey also treats bare CR and Unicode separators as line breaks.
        // Use its fast line index when the parser agrees about the row count.
        let extra_line = usize::from(
            self.key
                .as_ref()
                .is_some_and(|(_, lang, _)| *lang == Lang::Markdown),
        );
        let same_lines = tree.root_node().end_position().row + 1 == rope.len_lines() + extra_line;
        let change = input_edit(rope, edit, same_lines);
        tree.edit(&change);
        for child in self.injections.values_mut() {
            child.edit(&change);
        }
    }

    pub fn update(&mut self, buf: &Buffer, lang: Lang, visible: Range<usize>) {
        let key = (buf.version(), lang, visible.clone());
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let previous = self.key.replace(key).map(|(v, l, _)| (v, l));
        self.spans.clear();
        self.errors.clear();
        let rope = buf.rope();
        if lang == Lang::Plain || rope.len_bytes() > highlight::MAX_HIGHLIGHT_BYTES {
            self.tree = None;
            self.injections.clear();
            return;
        }

        // Read line by line: only the lines on screen are scanned.
        if lang == Lang::Env || lang == Lang::GoMod {
            self.tree = None;
            self.injections.clear();
            if !visible.is_empty() {
                let start = rope.line_to_byte(rope.byte_to_line(visible.start));
                let end = rope.line_to_byte(rope.byte_to_line(visible.end - 1) + 1);
                let text = rope.byte_slice(start..end).to_string();
                let tokens = if lang == Lang::Env {
                    highlight::env::tokens(&text, start)
                } else {
                    highlight::gomod::tokens(&text, start)
                };
                flatten(tokens, visible, &mut self.spans);
            }
            return;
        }

        // A line's meaning depends on the ones above it, so scan the whole
        // file once per edit and keep what's visible.
        if lang == Lang::Make {
            self.tree = None;
            self.injections.clear();
            let version = buf.version();
            if self.make.as_ref().map(|(v, _)| *v) != Some(version) {
                self.make = Some((version, highlight::make::tokens(&rope.to_string())));
            }
            let tokens = self.make.as_ref().map_or(&[][..], |(_, t)| t);
            let first = tokens.partition_point(|(r, _)| r.end <= visible.start);
            self.spans.extend(
                tokens[first..]
                    .iter()
                    .take_while(|(r, _)| r.start < visible.end)
                    .map(|(r, c)| (r.start.max(visible.start)..r.end.min(visible.end), *c)),
            );
            return;
        }

        let config = highlight::configuration(lang).expect("supported language");
        let mut previous_injections = Injections::new();
        if previous != Some((buf.version(), lang)) {
            if previous.is_some_and(|(_, l)| l != lang) {
                self.tree = None;
                self.injections.clear();
            }
            self.tree = parse(&mut self.parser, config, rope, &[], self.tree.as_ref());
            // Tree::edit moves included ranges too. Reuse a child only if
            // the outer grammar still identifies the same region and language.
            for ((lang, _), tree) in self.injections.drain() {
                if let [range] = tree.included_ranges().as_slice() {
                    previous_injections.insert((lang, *range), tree);
                }
            }
        }
        let Some(tree) = &self.tree else { return };
        if visible.is_empty() {
            return;
        }

        // Markdown is free-form prose. Recovery nodes aren't diagnostics.
        // YAML has its own checker with explanations (#48).
        if !matches!(lang, Lang::Markdown | Lang::Yaml) {
            decorations::syntax_errors(tree, rope, &visible, &mut self.errors);
        }
        let mut captures = Vec::new();
        let regions = query(
            &mut self.cursor,
            config,
            tree,
            rope,
            &visible,
            &mut captures,
        );
        // Markdown has a child tree per paragraph. Keep only visible ones
        // so scrolling through a large document doesn't slow every edit.
        if lang == Lang::Markdown {
            self.injections.retain(|(_, range), _| {
                range.start_byte < visible.end && range.end_byte > visible.start
            });
        }
        for (language, range) in regions {
            let config = highlight::configuration(language).expect("injected language");
            let key = (language, range);
            if let std::collections::hash_map::Entry::Vacant(entry) = self.injections.entry(key) {
                let old = previous_injections.get(&key);
                let Some(child) = parse(&mut self.parser, config, rope, &[range], old) else {
                    continue;
                };
                entry.insert(child);
            }
            if language != Lang::MarkdownInline {
                decorations::syntax_errors(
                    &self.injections[&key],
                    rope,
                    &visible,
                    &mut self.errors,
                );
            }
            query(
                &mut self.cursor,
                config,
                &self.injections[&key],
                rope,
                &visible,
                &mut captures,
            );
        }
        flatten(captures, visible.clone(), &mut self.spans);
        if lang.has_templates() {
            self.overlay_template(buf, lang, &visible);
        }
    }

    /// Lay Go template actions over the HTML colours, and drop HTML
    /// "syntax errors" that are only `{{ … }}` inside markup.
    fn overlay_template(&mut self, buf: &Buffer, lang: Lang, visible: &Range<usize>) {
        let version = (buf.version(), lang);
        if self.template.as_ref().map(|(v, _)| *v) != Some(version) {
            let text = buf.rope().to_string();
            self.template = Some((version, lang.overlay_tokens(&text)));
        }
        let Some((_, tokens)) = &self.template else {
            return;
        };
        let first = tokens.partition_point(|(r, _)| r.end <= visible.start);
        let top: Vec<Span> = tokens[first..]
            .iter()
            .take_while(|(r, _)| r.start < visible.end)
            .map(|(r, c)| (r.start.max(visible.start)..r.end.min(visible.end), *c))
            .collect();
        if top.is_empty() {
            return;
        }
        self.spans = crate::gotmpl::overlay(&self.spans, &top);
        let rope = buf.rope();
        self.errors.retain(|chars| {
            let bytes = rope.char_to_byte(chars.start)
                ..rope
                    .char_to_byte(chars.end)
                    .max(rope.char_to_byte(chars.start) + 1);
            let i = tokens.partition_point(|(r, _)| r.end <= bytes.start);
            !tokens.get(i).is_some_and(|(r, _)| r.start < bytes.end)
        });
    }
}

/// Tree-sitter columns count UTF-8 bytes. Only LF advances its row.
fn advance(mut point: Point, text: &str) -> Point {
    if let Some((_, tail)) = text.rsplit_once('\n') {
        point.row += text.bytes().filter(|&b| b == b'\n').count();
        point.column = tail.len();
    } else {
        point.column += text.len();
    }
    point
}

fn input_edit(rope: &Rope, edit: &Edit, same_lines: bool) -> InputEdit {
    let position = |at| {
        let byte = rope.char_to_byte(at);
        if !same_lines {
            let point = rope
                .byte_slice(..byte)
                .chunks()
                .fold(Point::default(), advance);
            return (byte, point);
        }
        let row = rope.char_to_line(at);
        (byte, Point::new(row, byte - rope.line_to_byte(row)))
    };
    let (start_byte, start_position) = position(edit.range.start);
    let (old_end_byte, old_end_position) = position(edit.range.end);
    InputEdit {
        start_byte,
        start_position,
        old_end_byte,
        old_end_position,
        new_end_byte: start_byte + edit.text.len(),
        new_end_position: advance(start_position, &edit.text),
    }
}

fn parse(
    parser: &mut Parser,
    config: &HighlightConfiguration,
    rope: &Rope,
    ranges: &[tree_sitter::Range],
    old: Option<&Tree>,
) -> Option<Tree> {
    parser.set_language(&config.language).ok()?;
    parser.set_included_ranges(ranges).ok()?;
    parser.parse_with_options(
        &mut |byte, _| {
            // The Markdown block grammar expects a line ending, including
            // while typing at EOF. Never put it in the rope or visible spans.
            if byte == rope.len_bytes() && config.language_name == "markdown" {
                return &b"\n"[..];
            }
            if byte >= rope.len_bytes() {
                return &[][..];
            }
            let (chunk, start, _, _) = rope.chunk_at_byte(byte);
            &chunk.as_bytes()[byte - start..]
        },
        old,
        None,
    )
}

fn query(
    cursor: &mut QueryCursor,
    config: &HighlightConfiguration,
    tree: &Tree,
    rope: &Rope,
    visible: &Range<usize>,
    out: &mut Vec<Span>,
) -> Vec<(Lang, tree_sitter::Range)> {
    let mut regions = Vec::new();
    cursor.set_byte_range(visible.clone());
    let mut captures = cursor.captures(&config.query, tree.root_node(), |node: Node| {
        rope.byte_slice(node.byte_range()).chunks()
    });
    while let Some((matched, i)) = captures.next() {
        let capture = matched.captures()[*i];
        let node = capture.node;
        let name = config.names()[capture.index as usize];
        if name == "injection.content" {
            let lang = match node.parent().map(|p| p.kind()) {
                _ if node.kind() == "inline" => Lang::MarkdownInline,
                Some("script_element") => Lang::JavaScript,
                Some("style_element") => Lang::Css,
                _ => continue,
            };
            regions.push((lang, node.range()));
        } else if let Some(index) = highlight::capture_index(name) {
            out.push((node.byte_range(), Some(index)));
        }
    }
    regions
}

/// Outer captures resume after inner ones (e.g. a string around an escape).
/// Keep the original bounds until sorting so a viewport can start inside
/// several nested tokens. Stable ties give later query patterns priority.
fn flatten(mut captures: Vec<Span>, visible: Range<usize>, out: &mut Vec<Span>) {
    captures.sort_by_key(|(r, _)| (r.start, std::cmp::Reverse(r.end)));
    let mut stack: Vec<(usize, Option<usize>)> = Vec::new();
    let mut at = visible.start;
    for (range, colour) in captures
        .into_iter()
        .chain([(visible.end..visible.end, None)])
    {
        let start = range.start.min(visible.end);
        while let Some(&(end, active)) = stack.last() {
            let stop = end.min(start);
            if at < stop {
                out.push((at..stop, active));
                at = stop;
            }
            if end > start {
                break;
            }
            stack.pop();
        }
        at = at.max(start);
        if range.end > at {
            stack.push((range.end, colour));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{Config, EditorCore, selection::Selection};

    fn editor(text: &str) -> EditorCore {
        EditorCore::new(text, Config::default())
    }

    // The standard editor runs the stock highlighter over a fresh parse.
    // Compare every byte, independent of where identical-colour runs split.
    fn compare(e: &mut EditorCore, lang: Lang, visible: Range<usize>) {
        let text = e.text();
        e.syntax.update(&e.buffer, lang, visible.clone());
        let preview = e.syntax.spans();
        assert!(
            preview
                .windows(2)
                .all(|pair| pair[0].0.end <= pair[1].0.start)
        );
        assert!(
            preview
                .iter()
                .all(|(r, _)| r.start >= visible.start && r.end <= visible.end)
        );
        let reference = highlight::spans(lang, &text);
        let at = |spans: &[Span], byte| {
            let i = spans.partition_point(|(r, _)| r.end <= byte);
            spans
                .get(i)
                .filter(|(r, _)| r.contains(&byte))
                .and_then(|(_, c)| *c)
        };
        for byte in visible {
            assert_eq!(
                at(preview, byte),
                at(&reference, byte),
                "{lang:?} byte {byte} in {text:?}"
            );
        }
    }

    fn compare_all(e: &mut EditorCore, lang: Lang) {
        compare(e, lang, 0..e.buffer.rope().len_bytes());
    }

    fn replace(e: &mut EditorCore, old: &str, new: &str) {
        let text = e.text();
        let start = text[..text.find(old).unwrap()].chars().count();
        e.select(start..start + old.chars().count());
        e.insert(new);
    }

    #[test]
    fn configuration_colours_follow_edits_wrapping_and_undo() {
        for (lang, src, old, new) in [
            (
                Lang::Yaml,
                "name: café\nserver: {enabled: true}\n",
                "true",
                "42",
            ),
            (Lang::Toml, "[a.b]\nname = 'café'\n", "a.b", "server"),
            (
                Lang::Env,
                "A=1\r\nURL=\"café ${HOST}#path\" # note\r\n",
                "HOST",
                "SERVER",
            ),
            // Changes what the lines after it mean.
            (
                Lang::Make,
                "define X\nendef\na: b\n\techo café $(A) # note\n",
                "endef",
                "end",
            ),
        ] {
            let mut e = editor(src);
            compare_all(&mut e, lang);
            replace(&mut e, old, new);
            compare_all(&mut e, lang);
            let text = e.text();
            let at = text.find("café").unwrap();
            compare(&mut e, lang, at + 1..text.len() - 1);
            e.undo();
            compare_all(&mut e, lang);
            assert!(!e.is_dirty());
        }
    }

    #[test]
    fn scrolling_markdown_drops_offscreen_paragraph_trees() {
        let mut e = editor("**abc**\n\n*def*\n\n[link](url)");
        for range in [0..7, 9..14, 16..27, 0..7] {
            compare(&mut e, Lang::Markdown, range);
            assert_eq!(e.syntax.injections.len(), 1);
        }
    }

    #[test]
    fn markdown_palette_changes_reuse_spans_without_edits() {
        use crate::theme::Colours;
        let mut e = editor("# Notes");
        e.syntax.update(&e.buffer, Lang::Markdown, 0..7);

        let role = e.syntax.spans()[0].1;
        let mut palette = crate::settings::Palette::default();
        let original = highlight::colour_of(role, &Colours::from_palette(&palette));
        palette.cyan = egui::Color32::from_rgb(12, 34, 56);
        assert_ne!(original, palette.cyan);
        assert_eq!(
            highlight::colour_of(role, &Colours::from_palette(&palette)),
            palette.cyan
        );
        assert_eq!(e.text(), "# Notes");
        assert!(!e.is_dirty());
    }

    #[test]
    fn markdown_edits_restore_inline_and_fence_boundaries() {
        let mut e = editor(
            "# Notes\n\nCafé **bold** and [link](url)\n\n```go\n**literal**\n```\n\n## After\n",
        );
        compare_all(&mut e, Lang::Markdown);
        replace(&mut e, "**bold**", "*changed*");
        compare(&mut e, Lang::Markdown, 18..34);
        replace(&mut e, "\n```\n", "\n");
        compare_all(&mut e, Lang::Markdown);
        e.undo();
        compare_all(&mut e, Lang::Markdown);
    }

    /// The fixture from issue #3, with a multibyte character before an action.
    const CARD: &str = "<style>.card { color: red }</style>\n\
{{- if .User }}\n\
  <div class=\"card\" title=\"{{ .User.Name }}\">café {{ template \"card\" . }}</div>\n\
  {{/* a comment */}}\n\
  {{ printf \"%s\" \"}}\" }}\n\
{{- end }}\n\
<script>const count = 1;</script>\n";

    fn name_at(e: &mut EditorCore, needle: &str) -> Option<&'static str> {
        let text = e.text();
        let at = text.find(needle).unwrap();
        e.syntax.update(&e.buffer, Lang::GoTemplate, 0..text.len());
        let spans = e.syntax.spans();
        let i = spans.partition_point(|(r, _)| r.end <= at);
        spans
            .get(i)
            .and_then(|(_, h)| h.map(|h| highlight::NAMES[h]))
    }

    #[test]
    fn go_template_actions_over_html_css_and_js() {
        let mut e = editor(CARD);
        assert_eq!(
            name_at(&mut e, "{{- if"),
            Some("variable.parameter"),
            "delimiter"
        );
        assert_eq!(name_at(&mut e, "if .User"), Some("keyword"));
        assert_eq!(
            name_at(&mut e, ".User }}"),
            Some("variable.builtin"),
            "field"
        );
        assert_eq!(
            name_at(&mut e, ".User.Name"),
            Some("variable.builtin"),
            "inside an attribute"
        );
        assert_eq!(name_at(&mut e, "template"), Some("keyword"));
        assert_eq!(name_at(&mut e, "\"card\" ."), Some("string"));
        assert_eq!(name_at(&mut e, "{{/*"), Some("comment"));
        assert_eq!(name_at(&mut e, "printf"), Some("function.builtin"));
        assert_eq!(name_at(&mut e, "\"}}\""), Some("string"), "quoted closer");
        // HTML, CSS and JavaScript keep their colours outside actions.
        assert_eq!(name_at(&mut e, "div class"), Some("tag"));
        assert_eq!(name_at(&mut e, "class="), Some("attribute"));
        assert_eq!(name_at(&mut e, "color"), Some("property"));
        assert_eq!(name_at(&mut e, "const"), Some("keyword"));
        compare_all(&mut e, Lang::GoTemplate);
    }

    #[test]
    fn go_template_colours_recover_when_a_closer_is_retyped() {
        let mut e = editor(CARD);
        compare_all(&mut e, Lang::GoTemplate);
        replace(&mut e, "{{ .User.Name }}", "{{ .User.Name ");
        compare_all(&mut e, Lang::GoTemplate);
        replace(&mut e, "{{ .User.Name ", "{{ .User.Name }}");
        compare_all(&mut e, Lang::GoTemplate);
        assert_eq!(name_at(&mut e, "template"), Some("keyword"));
        e.undo();
        compare_all(&mut e, Lang::GoTemplate);
    }

    #[test]
    fn template_markup_is_not_flagged_as_html_errors() {
        let mut e = editor("<input {{ if .On }}checked{{ end }} name=\"x\">\n");
        let len = e.buffer.rope().len_bytes();
        e.syntax.update(&e.buffer, Lang::GoTemplate, 0..len);
        assert!(e.syntax.errors.is_empty(), "{:?}", e.syntax.errors);
    }

    #[test]
    fn incremental_edits_undo_and_redo_match_fresh_highlights() {
        for (lang, source, old, new) in [
            (
                Lang::Go,
                "package main\r\n// café 中\r\nfunc f() { println(\"ab\\nt\") }\r\n",
                "println",
                "/* note */\nprint",
            ),
            (
                Lang::Css,
                "/* 😀 */ .card { color: #abc; width: 20px; }",
                "#abc",
                "rgb(0,1,2)",
            ),
            (
                Lang::JavaScript,
                "const greet = (x) => `Hi ${x.name}!`; console.log(greet(user));",
                "x.name",
                "x.id + 1",
            ),
            (
                Lang::Html,
                "<!-- hé -->\n<p title=\"ok\">hello</p>",
                "title=\"ok\"",
                "class=\"😀\"\ndata-n='1'",
            ),
        ] {
            let mut e = editor(source);
            compare_all(&mut e, lang);
            replace(&mut e, old, new);
            assert!(e.syntax.tree.as_ref().unwrap().root_node().has_changes());
            compare_all(&mut e, lang);
            e.undo();
            assert_eq!(e.text(), source);
            compare_all(&mut e, lang);
            e.redo();
            compare_all(&mut e, lang);
        }
    }

    #[test]
    fn embedded_css_and_javascript_follow_edits_and_undo() {
        let mut e = editor(
            "<h1>é</h1>\n<style>.a { color: red; }</style>\n<script>const n = 1; alert(n);</script><style>p {height: 2px}</style>",
        );
        compare_all(&mut e, Lang::Html);
        assert_eq!(e.syntax.injections.len(), 3);
        for (old, new) in [
            ("é", "中\r\n😀"),
            ("red", "#ccc;\n width: 10px"),
            ("1;", "'é';"),
            ("<script>", "<div>"),
            ("</style>", ""),
        ] {
            replace(&mut e, old, new);
            compare_all(&mut e, Lang::Html);
            e.undo();
            compare_all(&mut e, Lang::Html);
            assert_eq!(e.syntax.injections.len(), 3);
        }
    }

    #[test]
    fn scrolling_queries_only_intersecting_tokens_and_reuses_trees() {
        let source =
            "<style>p {color: red}</style>\n<script>/* a\nlong comment */ const n = 1;</script>";
        let mut e = editor(source);
        let start = source.find("long").unwrap();
        compare(&mut e, Lang::Html, start..start + 4);
        assert_eq!(e.syntax.injections.len(), 1);
        let id = |tree: &Tree| tree.root_node().id();
        let html = id(e.syntax.tree.as_ref().unwrap());
        let js = id(e.syntax.injections.values().next().unwrap());
        let start = source.find("const").unwrap();
        compare(&mut e, Lang::Html, start..start + 3);
        assert_eq!(id(e.syntax.tree.as_ref().unwrap()), html);
        assert_eq!(id(e.syntax.injections.values().next().unwrap()), js);
        compare(&mut e, Lang::Html, 0..20);
        assert_eq!(e.syntax.injections.len(), 2);
        assert_eq!(id(e.syntax.tree.as_ref().unwrap()), html);
    }

    #[test]
    fn multiple_edits_before_drawing_keep_correct_coordinates() {
        let mut e = editor("package p\nfunc one() {}\nfunc two() {}\n");
        compare_all(&mut e, Lang::Go);
        e.set_cursor(Selection::cursor(10), false);
        e.add_cursor(Selection::cursor(24));
        e.insert("// 中\r\n");
        e.insert("/* hello */ ");
        compare_all(&mut e, Lang::Go);
        e.select_all();
        e.tab();
        compare_all(&mut e, Lang::Go);
        e.undo();
        e.undo();
        compare_all(&mut e, Lang::Go);
        e.redo();
        compare_all(&mut e, Lang::Go);
    }

    #[test]
    fn file_reload_language_change_and_size_limit_discard_stale_trees() {
        let mut e = editor("<style>p { color: red; }</style>");
        compare_all(&mut e, Lang::Html);
        compare_all(&mut e, Lang::JavaScript);
        assert!(e.syntax.injections.is_empty());
        e.set_text("function main() { return 1; }");
        assert!(e.syntax.tree.is_none());
        compare_all(&mut e, Lang::JavaScript);
        compare_all(&mut e, Lang::Plain);
        assert!(e.syntax.tree.is_none());
        e.set_text(&"a".repeat(highlight::MAX_HIGHLIGHT_BYTES + 1));
        for lang in [
            Lang::JavaScript,
            Lang::Markdown,
            Lang::Yaml,
            Lang::Toml,
            Lang::Env,
            Lang::Make,
        ] {
            e.syntax.update(&e.buffer, lang, 0..30);
            assert!(e.syntax.spans().is_empty());
            assert!(e.syntax.tree.is_none());
        }
        e.select_all();
        e.insert("let x = 1;");
        compare_all(&mut e, Lang::JavaScript);
    }

    #[test]
    fn only_visible_spans_are_returned_inside_a_multichunk_string() {
        let mut e = editor(&format!(
            "package main\nvar str = `{}\nend`\n",
            "é".repeat(3000)
        ));
        compare(&mut e, Lang::Go, 3001..3015);
        assert_eq!(e.syntax.spans().len(), 1);
        replace(&mut e, "str = `", "str = /*");
        compare(&mut e, Lang::Go, 3001..3015);
        e.undo();
        compare(&mut e, Lang::Go, 3001..3015);
    }

    #[test]
    fn tree_sitter_points_use_lf_and_utf8_byte_columns() {
        let text = "é\n中\r\nπ\rX\u{2028}a";
        let rope = Rope::from_str(text);
        let change = input_edit(
            &rope,
            &Edit {
                range: 2..rope.len_chars(),
                text: "β\r\n中".into(),
            },
            false,
        );
        assert_eq!(change.start_byte, 3);
        assert_eq!(change.start_position, Point::new(1, 0));
        assert_eq!(change.old_end_position, Point::new(2, 8));
        assert_eq!(change.new_end_position, Point::new(2, 3));
        assert_eq!(change.new_end_byte, 10);
    }

    #[test]
    fn retained_go_tree_reuses_unaffected_declarations() {
        let mut e =
            editor("package p\nfunc first() int { return 1 }\nfunc second() int { return 2 }\n");
        compare_all(&mut e, Lang::Go);
        let before = e.syntax.tree.clone().unwrap();
        let first = before.root_node().named_child(1).unwrap().id();
        replace(&mut e, "return 2", "return 33");
        compare_all(&mut e, Lang::Go);
        let after = e.syntax.tree.as_ref().unwrap();
        assert_eq!(first, after.root_node().named_child(1).unwrap().id());
    }
}
