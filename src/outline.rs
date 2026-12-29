//! What's in a file, for the Structure panel (#68): Go declarations,
//! Markdown headings, YAML and TOML keys, CSS rules, Makefile targets, and
//! the templates and classes in a page.

use std::path::Path;

use egui_phosphor::regular as icon;
use tree_sitter::{Node, Parser, Tree};

use crate::highlight::Lang;
use crate::index::{self, Kind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// "function", "heading", …
    pub what: &'static str,
    pub icon: &'static str,
    /// Levels in from the edge.
    pub depth: usize,
    /// First and last lines, 0-based.
    pub line: usize,
    pub end: usize,
}

/// Whether files in `lang` have an outline.
pub fn supported(lang: Lang) -> bool {
    match lang {
        Lang::Go | Lang::Html | Lang::GoTemplate | Lang::Css => true,
        Lang::Markdown | Lang::Yaml | Lang::Toml | Lang::Make => true,
        Lang::JavaScript
        | Lang::Shell
        | Lang::Python
        | Lang::Env
        | Lang::GoMod
        | Lang::MarkdownInline
        | Lang::Plain => false,
    }
}

/// The entries of `text`, in file order.
pub fn outline(lang: Lang, text: &str) -> Vec<Entry> {
    match lang {
        Lang::Go => go(text),
        Lang::Html | Lang::GoTemplate => symbols("page.html", text),
        Lang::Markdown => markdown(text),
        Lang::Css => nested(tree_sitter_css::LANGUAGE, text, css_rule),
        Lang::Yaml => nested(tree_sitter_yaml::LANGUAGE, text, yaml_key),
        Lang::Toml => nested(tree_sitter_toml_ng::LANGUAGE, text, toml_key),
        Lang::Make => makefile(text),
        Lang::JavaScript
        | Lang::Shell
        | Lang::Python
        | Lang::Env
        | Lang::GoMod
        | Lang::MarkdownInline
        | Lang::Plain => Vec::new(),
    }
}

/// The innermost entry `line` is in.
pub fn at(entries: &[Entry], line: usize) -> Option<usize> {
    entries
        .iter()
        .rposition(|e| (e.line..=e.end).contains(&line))
}

fn parse(language: tree_sitter_language::LanguageFn, text: &str) -> Option<Tree> {
    let mut parser = Parser::new();
    parser.set_language(&language.into()).ok()?;
    parser.parse(text, None)
}

/// The line of each byte offset.
struct Lines(Vec<usize>);

impl Lines {
    fn new(text: &str) -> Self {
        let breaks = text.bytes().enumerate().filter(|(_, b)| *b == b'\n');
        Self(breaks.map(|(i, _)| i).collect())
    }

    fn of(&self, byte: usize) -> usize {
        self.0.partition_point(|b| *b < byte)
    }

    /// A node's first and last lines. Some end after the blank lines below.
    fn span(&self, text: &str, node: Node) -> (usize, usize) {
        let start = node.start_byte();
        let end = start + text[node.byte_range()].trim_end().len();
        (self.of(start), self.of(end.max(start)))
    }
}

/// Symbols from the project index's reader, one line each.
fn symbols(file: &str, text: &str) -> Vec<Entry> {
    let found = index::scan_text(Path::new(file), text);
    let entry = |s: &index::Symbol| Entry {
        name: s.title(),
        what: s.kind.label(),
        icon: s.kind.icon(),
        depth: 0,
        line: s.line,
        end: s.line,
    };
    index::places(&found).into_iter().map(entry).collect()
}

/// Declarations run to their end; what's registered in one sits inside it.
fn go(text: &str) -> Vec<Entry> {
    let mut entries = symbols("file.go", text);
    let Some(tree) = parse(tree_sitter_go::LANGUAGE, text) else {
        return entries;
    };
    let lines = Lines::new(text);
    let root = tree.root_node();
    let mut cursor = root.walk();
    let spans: Vec<_> = root
        .named_children(&mut cursor)
        .map(|n| lines.span(text, n))
        .collect();
    let inside = [Kind::Route.label(), Kind::Template.label()];
    for e in &mut entries {
        if inside.contains(&e.what) {
            e.depth = 1;
        } else if let Some((_, end)) = spans.iter().find(|(a, b)| (*a..=*b).contains(&e.line)) {
            e.end = *end;
        }
    }
    entries
}

/// A node's name, what it is, and its icon.
type Named = (String, &'static str, &'static str);

/// Entries for the nodes `name` names, inside the ones that hold them.
fn nested(
    language: tree_sitter_language::LanguageFn,
    text: &str,
    name: fn(Node, &str) -> Option<Named>,
) -> Vec<Entry> {
    let Some(tree) = parse(language, text) else {
        return Vec::new();
    };
    let lines = Lines::new(text);
    let mut entries = Vec::new();
    // Where each entry around the node ends.
    let mut holders: Vec<usize> = Vec::new();
    each(&tree, |node| {
        if let Some((name, what, icon)) = name(node, text).filter(|(n, ..)| !n.is_empty()) {
            holders.retain(|end| *end > node.start_byte());
            let (line, end) = lines.span(text, node);
            entries.push(Entry {
                name,
                what,
                icon,
                depth: holders.len(),
                line,
                end,
            });
            holders.push(node.end_byte());
        }
    });
    entries
}

/// Visit every node in file order, without recursing: a broken or hostile
/// file can nest very deeply.
fn each<'t>(tree: &'t Tree, mut visit: impl FnMut(Node<'t>)) {
    let mut cursor = tree.walk();
    loop {
        visit(cursor.node());
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn css_rule(node: Node, text: &str) -> Option<Named> {
    if !matches!(
        node.kind(),
        "rule_set" | "media_statement" | "supports_statement" | "keyframes_statement" | "at_rule"
    ) {
        return None;
    }
    let mut cursor = node.walk();
    let body = node
        .named_children(&mut cursor)
        .find(|n| matches!(n.kind(), "block" | "keyframe_block_list"))?;
    let name = one_line(&text[node.start_byte()..body.start_byte()]);
    Some((name, "rule", icon::PALETTE))
}

fn yaml_key(node: Node, text: &str) -> Option<Named> {
    if !matches!(node.kind(), "block_mapping_pair" | "flow_pair") {
        return None;
    }
    let key = &text[node.child_by_field_name("key")?.byte_range()];
    let quoted = ['"', '\''].into_iter().find_map(|q| {
        let inside = key.strip_prefix(q)?.strip_suffix(q)?;
        Some(inside)
    });
    Some((one_line(quoted.unwrap_or(key)), "key", icon::KEY))
}

fn toml_key(node: Node, text: &str) -> Option<Named> {
    let (what, icon) = match node.kind() {
        "table" | "table_array_element" => ("table", icon::BRACKETS_SQUARE),
        "pair" => ("key", icon::KEY),
        _ => return None,
    };
    let mut cursor = node.walk();
    let key = node
        .named_children(&mut cursor)
        .find(|n| matches!(n.kind(), "bare_key" | "quoted_key" | "dotted_key"))?;
    Some((one_line(&text[key.byte_range()]), what, icon))
}

/// Headings, each holding everything down to the next at its level or above.
fn markdown(text: &str) -> Vec<Entry> {
    // The grammar wants a line ending on the last line.
    let text = &format!("{}\n", text.trim_end());
    let Some(tree) = parse(tree_sitter_md::LANGUAGE, text) else {
        return Vec::new();
    };
    let lines = Lines::new(text);
    let last = lines.0.len() - 1;
    let mut entries: Vec<Entry> = Vec::new();
    // The headings above, as (level, index).
    let mut open: Vec<(usize, usize)> = Vec::new();
    each(&tree, |node| {
        if !matches!(node.kind(), "atx_heading" | "setext_heading") {
            return;
        }
        let mut cursor = node.walk();
        let level = node.children(&mut cursor).find_map(|n| {
            let digit = n
                .kind()
                .strip_prefix("atx_h")
                .or(n.kind().strip_prefix("setext_h"))?;
            digit.chars().next()?.to_digit(10)
        });
        let (Some(level), Some(content)) = (level, node.child_by_field_name("heading_content"))
        else {
            return;
        };
        let level = level as usize;
        let name = one_line(&text[content.byte_range()]);
        // `## Title ##`
        let bare = name.trim_end_matches('#');
        let name = if bare.ends_with(' ') {
            bare.trim_end()
        } else {
            &name
        };
        if name.is_empty() {
            return;
        }
        let line = lines.of(node.start_byte());
        while let Some((_, above)) = open.pop_if(|(l, _)| *l >= level) {
            entries[above].end = line - 1;
        }
        open.push((level, entries.len()));
        entries.push(Entry {
            name: name.to_owned(),
            what: "heading",
            icon: icon::TEXT_H,
            depth: open.len() - 1,
            line,
            end: last,
        });
    });
    entries
}

fn makefile(text: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    for (names, line, end) in crate::makefile::rules(text) {
        for name in names {
            entries.push(Entry {
                name: name.to_owned(),
                what: "target",
                icon: icon::TARGET,
                depth: 0,
                line,
                end,
            });
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each entry as "  name first-last", indented by depth, 1-based lines.
    fn shown(lang: Lang, text: &str) -> Vec<String> {
        assert!(supported(lang));
        outline(lang, text)
            .iter()
            .map(|e| {
                let pad = "  ".repeat(e.depth);
                format!("{pad}{} {}-{}", e.name, e.line + 1, e.end + 1)
            })
            .collect()
    }

    #[test]
    fn go_declarations_with_their_routes() {
        let text = "package p\n\nconst (\n\ta = 1\n\tb = 2\n)\n\ntype Store struct {\n\tn int\n}\n\n\
                    func (s *Store) Get() {\n\treturn\n}\n\nfunc routes() {\n\tmux.Handle(\"/x\", h)\n\tx()\n}\n";
        assert_eq!(
            shown(Lang::Go, text),
            [
                "a 4-6",
                "b 5-6",
                "Store 8-10",
                "Store.Get 12-14",
                "routes 16-19",
                "  /x 17-17"
            ]
        );
        let entries = outline(Lang::Go, text);
        let name = |line: usize| at(&entries, line - 1).map(|i| entries[i].name.as_str());
        assert_eq!(name(9), Some("Store"));
        assert_eq!(name(11), None, "between declarations");
        assert_eq!(name(17), Some("/x"));
        assert_eq!(name(18), Some("routes"), "back in the function");
    }

    #[test]
    fn markdown_headings_but_not_in_code() {
        let text = "Intro\n\n# One ##\ntext\n\n## Two `x`\n\n```sh\n# not a heading\n```\n\nThree\n-----\n\n# Four\nend\n";
        assert_eq!(
            shown(Lang::Markdown, text),
            ["One 3-14", "  Two `x` 6-11", "  Three 12-14", "Four 15-16"]
        );
        // Starting at ## isn't indented.
        assert_eq!(shown(Lang::Markdown, "## A\n### B"), ["A 1-2", "  B 2-2"]);
    }

    #[test]
    fn yaml_keys_nested() {
        let text = "on: push\n\"jobs\":\n  build:\n    steps:\n      - name: One\n        run: |\n          key: not one\n      - name: Two\nlast: {a: 1}\n";
        assert_eq!(
            shown(Lang::Yaml, text),
            [
                "on 1-1",
                "jobs 2-8",
                "  build 3-8",
                "    steps 4-8",
                "      name 5-5",
                "      run 6-7",
                "      name 8-8",
                "last 9-9",
                "  a 9-9",
            ]
        );
    }

    #[test]
    fn toml_tables_and_keys() {
        let text = "name = \"x\"\n\n[package.meta]\na.b = [\n  1,\n]\n\n[[bin]]\npath = \"y\"\n";
        assert_eq!(
            shown(Lang::Toml, text),
            [
                "name 1-1",
                "package.meta 3-6",
                "  a.b 4-6",
                "bin 8-9",
                "  path 9-9"
            ]
        );
    }

    #[test]
    fn css_rules_and_what_holds_them() {
        let text = "/* .no {} */\n.a,\n.b > p { color: red; }\n@media (min-width: 1px) {\n  .c { x: y }\n}\n@keyframes spin {\n  from { a: b }\n}\n@import \"x\";\n";
        assert_eq!(
            shown(Lang::Css, text),
            [
                ".a, .b > p 2-3",
                "@media (min-width: 1px) 4-6",
                "  .c 5-5",
                "@keyframes spin 7-9"
            ]
        );
    }

    #[test]
    fn makefile_targets() {
        let text = "X := 1\n.PHONY: all\n\nall: build ## Everything\n\techo a: b\n\nbuild test:\n\tgo build\n%.o: %.c\n\tcc\n";
        assert_eq!(
            shown(Lang::Make, text),
            ["all 4-5", "build 7-8", "test 7-8"]
        );
    }

    #[test]
    fn templates_and_classes_in_a_page() {
        let text = "{{define \"row\"}}<p></p>{{end}}\n<style>\n.card { x: y }\n</style>\n";
        for lang in [Lang::Html, Lang::GoTemplate] {
            assert_eq!(shown(lang, text), ["row 1-1", "card 3-3"]);
        }
    }

    #[test]
    fn broken_and_unsupported_files_are_safe() {
        for lang in [Lang::JavaScript, Lang::Env, Lang::Plain] {
            assert!(!supported(lang) && outline(lang, "a: b\n").is_empty());
        }
        for lang in [
            Lang::Go,
            Lang::Markdown,
            Lang::Yaml,
            Lang::Toml,
            Lang::Css,
            Lang::Make,
            Lang::Html,
        ] {
            for text in [
                "",
                "\n",
                "é: [{(",
                "# \n",
                "a:\n- b: \"\n",
                "@media {",
                "func (",
                "[",
                ":\n",
            ] {
                let lines = text.split('\n').count();
                for e in outline(lang, text) {
                    assert!(e.line <= e.end && e.end < lines, "{lang:?} {text:?} {e:?}");
                }
            }
        }
    }
}
