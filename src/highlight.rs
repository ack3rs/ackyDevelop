//! Syntax colouring with tree-sitter. Grammars, queries and the capture → palette colour
//! mapping. The editor parses incrementally and queries retained trees in
//! `editor/syntax.rs`; `spans` here is a whole-file reference for tests.

#[cfg(test)]
use std::ops::Range;
use std::path::Path;
use std::sync::OnceLock;

use egui::Color32;
use tree_sitter_highlight::HighlightConfiguration;
#[cfg(test)]
use tree_sitter_highlight::{HighlightEvent, Highlighter};

use crate::theme::Colours;

pub(crate) mod env;
pub(crate) mod gomod;
pub(crate) mod make;
pub(crate) mod yaml;

/// Files bigger than this are shown uncoloured, to keep typing responsive.
pub(crate) const MAX_HIGHLIGHT_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Go,
    Html,
    /// HTML with Go template actions (`.gohtml`, `.tmpl`): parsed as HTML,
    /// with `{{ … }}` coloured on top by `crate::gotmpl`.
    GoTemplate,
    Css,
    JavaScript,
    Yaml,
    Toml,
    Env,
    Make,
    /// go.mod, go.sum and go.work (#115).
    GoMod,
    /// sh, bash and zsh scripts (#12).
    Shell,
    Python,
    Markdown,
    MarkdownInline,
    Plain,
}

impl Lang {
    /// Go template actions (`{{ … }}`) are coloured on top: `.gohtml`, and
    /// YAML for Helm charts.
    pub fn has_templates(self) -> bool {
        matches!(self, Self::GoTemplate | Self::Yaml)
    }

    /// What is laid over the grammar's colours (see `has_templates`).
    pub fn overlay_tokens(self, text: &str) -> Vec<crate::gotmpl::Token> {
        match self {
            Self::Yaml => yaml::tokens(text),
            _ => crate::gotmpl::tokens(text),
        }
    }

    pub fn from_path(path: &Path) -> Self {
        let file = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        if file == ".env" || file.starts_with(".env.") || file.ends_with(".env") {
            return Self::Env;
        }
        if matches!(
            file.as_str(),
            "go.mod" | "go.sum" | "go.work" | "go.work.sum"
        ) {
            return Self::GoMod;
        }
        if file == "cargo.lock" {
            return Self::Toml;
        }
        if matches!(file.as_str(), "makefile" | "gnumakefile") {
            return Self::Make;
        }
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "md" | "markdown" => Self::Markdown,
            "yaml" | "yml" => Self::Yaml,
            "toml" => Self::Toml,
            "mk" => Self::Make,
            "go" => Self::Go,
            "html" | "htm" | "templ" => Self::Html,
            "tmpl" | "gohtml" | "gotmpl" => Self::GoTemplate,
            "css" => Self::Css,
            "js" | "mjs" | "cjs" => Self::JavaScript,
            "sh" | "bash" | "zsh" => Self::Shell,
            "py" => Self::Python,
            _ => Self::Plain,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Go => "Go",
            Self::Html => "HTML",
            Self::GoTemplate => "Go Template",
            Self::Css => "CSS",
            Self::JavaScript => "JavaScript",
            Self::Markdown | Self::MarkdownInline => "Markdown",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
            Self::Env => "Env",
            Self::Make => "Makefile",
            Self::GoMod => "Go Modules",
            Self::Shell => "Shell",
            Self::Python => "Python",
            Self::Plain => "Plain Text",
        }
    }
}

/// Capture names we colour. tree-sitter matches the longest dotted prefix,
/// so `function.method` falls back to `function` if not listed.
pub(crate) const NAMES: &[&str] = &[
    "markup.heading",
    "markup.list",
    "markup.quote",
    "markup.code",
    "markup.link",
    "markup.bold",
    "markup.italic",
    "boolean",
    "attribute",
    "comment",
    "constant",
    "constant.builtin",
    "constructor",
    "embedded",
    "escape",
    "function",
    "function.builtin",
    "keyword",
    "number",
    // YAML's numbers: yellow, where other languages' stay purple.
    "number.yaml",
    "operator",
    "property",
    "punctuation",
    "string",
    "string.special",
    "tag",
    "type",
    // No plain "variable": identifiers stay in the default text colour.
    "variable.builtin",
    // A field read (`s.listenAddr`): plain text, in place of the grammar's
    // `property` (see highlight/go.scm).
    "variable.member",
    "variable.parameter",
];

/// Colour for a highlight index from [`spans`] (None = plain text).
/// Whether a highlight marks a string.
pub fn is_string(highlight: Option<usize>) -> bool {
    highlight.is_some_and(|h| NAMES[h].starts_with("string"))
}

pub fn colour_of(highlight: Option<usize>, c: &Colours) -> Color32 {
    highlight.map_or(c.text, |h| colour(NAMES[h], c))
}

/// Colour for a capture name.
fn colour(name: &str, c: &Colours) -> Color32 {
    match name {
        "markup.heading" => c.cyan,
        "markup.list" | "markup.bold" => c.red,
        "markup.quote" => c.green,
        "comment" => c.comment,
        "markup.link" => c.purple,
        "markup.italic" => c.orange,
        "markup.code" => c.pink,
        "string" | "string.special" | "escape" => c.pink,
        "keyword" | "operator" | "tag" => c.red,
        "function" | "function.builtin" => c.function,
        "attribute" => c.attribute,
        "variable.member" => c.text,
        "type" | "constructor" | "property" => c.cyan,
        "variable.parameter" => c.orange,
        "number.yaml" => c.yellow,
        "boolean" | "number" | "constant" | "constant.builtin" | "variable.builtin" => c.purple,
        "punctuation" => c.text_dim,
        // Plain identifiers stay in the default text colour; colouring
        // every name purple is too loud.
        _ => c.text,
    }
}

struct Configs {
    markdown: HighlightConfiguration,
    inline: HighlightConfiguration,
    yaml: HighlightConfiguration,
    toml: HighlightConfiguration,
    go: HighlightConfiguration,
    html: HighlightConfiguration,
    css: HighlightConfiguration,
    js: HighlightConfiguration,
    shell: HighlightConfiguration,
    python: HighlightConfiguration,
}

impl Configs {
    fn get(&self, lang: Lang) -> Option<&HighlightConfiguration> {
        match lang {
            Lang::Markdown => Some(&self.markdown),
            Lang::MarkdownInline => Some(&self.inline),
            Lang::Go => Some(&self.go),
            // Templates are parsed as HTML; actions are laid on top.
            Lang::Html | Lang::GoTemplate => Some(&self.html),
            Lang::Css => Some(&self.css),
            Lang::JavaScript => Some(&self.js),
            Lang::Shell => Some(&self.shell),
            Lang::Python => Some(&self.python),
            Lang::Yaml => Some(&self.yaml),
            Lang::Toml => Some(&self.toml),
            Lang::Env | Lang::Make | Lang::GoMod | Lang::Plain => None,
        }
    }

    #[cfg(test)]
    fn by_name(&self, name: &str) -> Option<&HighlightConfiguration> {
        match name {
            "markdown_inline" => Some(&self.inline),
            "javascript" | "js" => Some(&self.js),
            "css" => Some(&self.css),
            "html" => Some(&self.html),
            "go" => Some(&self.go),
            _ => None,
        }
    }
}

fn config(
    language: tree_sitter_language::LanguageFn,
    name: &str,
    highlights: &str,
    injections: &str,
) -> HighlightConfiguration {
    let highlights = without_catch_all_variables(highlights);
    let mut config =
        HighlightConfiguration::new(language.into(), name, &highlights, injections, "")
            .expect("bundled tree-sitter queries are valid");
    config.configure(NAMES);
    config
}

/// Drop lines like `(identifier) @variable`. The bundled queries list them
/// last as a fallback, but this highlighter lets that later match win over
/// earlier, more specific ones (function names, calls), so they would all
/// come out as plain variables.
fn without_catch_all_variables(query: &str) -> String {
    query
        .lines()
        .filter(|line| {
            let line = line.trim();
            let catch_all = line.starts_with('(')
                && line.ends_with("@variable")
                && line.matches('(').count() == 1;
            !catch_all
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn configs() -> &'static Configs {
    static CONFIGS: OnceLock<Configs> = OnceLock::new();
    CONFIGS.get_or_init(|| Configs {
        markdown: config(
            tree_sitter_md::LANGUAGE,
            "markdown",
            include_str!("highlight/markdown.scm"),
            r#"((inline) @injection.content (#set! injection.language "markdown_inline") (#set! injection.include-children))"#,
        ),
        inline: config(
            tree_sitter_md::INLINE_LANGUAGE,
            "markdown_inline",
            include_str!("highlight/inline.scm"),
            "",
        ),
        yaml: config(tree_sitter_yaml::LANGUAGE, "yaml", include_str!("highlight/yaml.scm"), ""),
        toml: config(tree_sitter_toml_ng::LANGUAGE, "toml", include_str!("highlight/toml.scm"), ""),
        go: config(
            tree_sitter_go::LANGUAGE,
            "go",
            &format!(
                "{}\n{}",
                tree_sitter_go::HIGHLIGHTS_QUERY,
                include_str!("highlight/go.scm")
            ),
            "",
        ),
        html: config(
            tree_sitter_html::LANGUAGE,
            "html",
            tree_sitter_html::HIGHLIGHTS_QUERY,
            tree_sitter_html::INJECTIONS_QUERY,
        ),
        css: config(
            tree_sitter_css::LANGUAGE,
            "css",
            tree_sitter_css::HIGHLIGHTS_QUERY,
            "",
        ),
        js: config(
            tree_sitter_javascript::LANGUAGE,
            "javascript",
            tree_sitter_javascript::HIGHLIGHT_QUERY,
            tree_sitter_javascript::INJECTIONS_QUERY,
        ),
        shell: config(
            tree_sitter_bash::LANGUAGE,
            "bash",
            tree_sitter_bash::HIGHLIGHT_QUERY,
            "",
        ),
        python: config(
            tree_sitter_python::LANGUAGE,
            "python",
            tree_sitter_python::HIGHLIGHTS_QUERY,
            "",
        ),
    })
}

/// Reuse the bundled queries for the preview's range-limited cursors.
pub(crate) fn configuration(lang: Lang) -> Option<&'static HighlightConfiguration> {
    configs().get(lang)
}

/// Resolve the bundled dotted captures to the same palette entries as
/// HighlightConfiguration::configure, e.g. function.method → function.
pub(crate) fn capture_index(mut name: &str) -> Option<usize> {
    loop {
        if let Some(index) = NAMES.iter().position(|&n| n == name) {
            return Some(index);
        }
        name = name.rsplit_once('.')?.0;
    }
}

/// Byte ranges and the index into [`NAMES`] that colours them (None = plain),
/// from a fresh whole-file parse. The editor parses incrementally
/// (`editor::syntax`); tests use this as the reference.
#[cfg(test)]
pub fn spans(lang: Lang, text: &str) -> Vec<(Range<usize>, Option<usize>)> {
    let plain = || vec![(0..text.len(), None)];
    if text.len() > MAX_HIGHLIGHT_BYTES {
        return plain();
    }
    if lang == Lang::Env {
        return env::tokens(text, 0);
    }
    if lang == Lang::GoMod {
        return gomod::tokens(text, 0);
    }
    if lang == Lang::Make {
        return make::tokens(text);
    }
    let configs = configs();
    let Some(config) = configs.get(lang) else {
        return plain();
    };
    if lang == Lang::Markdown && !text.ends_with('\n') {
        let mut ranges = spans(lang, &format!("{text}\n"));
        ranges.retain(|(r, _)| r.start < text.len());
        if let Some((r, _)) = ranges.last_mut() {
            r.end = text.len();
        }
        return ranges;
    }
    let mut highlighter = Highlighter::new();
    let Ok(events) = highlighter.highlight(config, text.as_bytes(), None, None, |name| {
        configs.by_name(name)
    }) else {
        return plain();
    };

    let mut out = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for event in events {
        match event {
            Ok(HighlightEvent::Source { start, end }) => {
                out.push((start..end, stack.last().copied()))
            }
            Ok(HighlightEvent::HighlightStart(h)) => stack.push(h.0),
            Ok(HighlightEvent::HighlightEnd) => {
                stack.pop();
            }
            Err(_) => return plain(),
        }
    }
    if lang.has_templates() {
        out = crate::gotmpl::overlay(&out, &lang.overlay_tokens(text));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_fields_keys_and_method_calls_are_coloured_like_goland() {
        let text = "package main\n\nfunc f() {\n\tsvr := &http.Server{\n\t\tAddr: s.listenAddr,\n\t}\n\ts.serverMu.Lock()\n\tl.SetDefault(svr)\n}\n\ntype T struct {\n\tName string\n}\n\nfunc (t T) Run() {}\n";
        let named = |word: &str| {
            let at = text.find(word).unwrap();
            spans(Lang::Go, text)
                .into_iter()
                .find(|(r, _)| r.contains(&at))
                .and_then(|(_, h)| h.map(|h| NAMES[h]))
        };
        assert_eq!(named("Addr"), Some("attribute"), "a key in a literal");
        assert_eq!(named("Name"), Some("attribute"), "a field in a struct");
        assert_eq!(named("Lock"), Some("function"), "a method call");
        assert_eq!(named("SetDefault"), Some("function"), "a call on a package");
        assert_eq!(named("Run"), Some("function"), "a method's name");
        assert_eq!(named("listenAddr"), Some("variable.member"), "a field read");
        let c = crate::theme::Colours::from_palette(&crate::settings::Palette::default());
        assert_eq!(colour("variable.member", &c), c.text);
        assert_eq!(colour("attribute", &c), Color32::from_rgb(0xB8, 0xB0, 0xF2));
    }

    #[test]
    fn comments_and_functions_have_their_own_colours() {
        let c = crate::theme::Colours::from_palette(&crate::settings::Palette::default());
        assert_eq!(colour("comment", &c), Color32::from_rgb(0x85, 0x83, 0x85));
        assert_eq!(colour("function", &c), Color32::from_rgb(0xBF, 0xDF, 0x90));
        assert_eq!(colour("function.builtin", &c), colour("function", &c));
        // Types stay cyan, and green (Run, added files) stays green.
        assert_eq!(colour("type", &c), c.cyan);
        assert_eq!(c.green, Color32::from_rgb(0xA9, 0xDC, 0x76));
    }

    fn name_at(lang: Lang, text: &str, needle: &str) -> Option<&'static str> {
        let at = text.find(needle).unwrap();
        spans(lang, text)
            .into_iter()
            .find(|(r, _)| r.contains(&at))
            .and_then(|(_, h)| h.map(|i| NAMES[i]))
    }

    #[test]
    fn detects_language_from_extension() {
        assert_eq!(Lang::from_path(Path::new("main.go")), Lang::Go);
        assert_eq!(Lang::from_path(Path::new("index.gohtml")), Lang::GoTemplate);
        assert_eq!(Lang::from_path(Path::new("card.TMPL")), Lang::GoTemplate);
        assert_eq!(Lang::from_path(Path::new("page.html")), Lang::Html);
        assert_eq!(Lang::GoTemplate.name(), "Go Template");
        assert_eq!(Lang::from_path(Path::new("site.CSS")), Lang::Css);
        assert_eq!(Lang::from_path(Path::new("README")), Lang::Plain);
    }

    #[test]
    fn shell_and_python_are_coloured() {
        assert_eq!(Lang::from_path(Path::new("run.sh")), Lang::Shell);
        assert_eq!(Lang::from_path(Path::new("x.zsh")), Lang::Shell);
        assert_eq!(Lang::from_path(Path::new("tool.py")), Lang::Python);
        let sh = "if [ -n \"$x\" ]; then echo hi; fi # done";
        assert_eq!(name_at(Lang::Shell, sh, "if"), Some("keyword"));
        assert_eq!(name_at(Lang::Shell, sh, "\"$x"), Some("string"));
        assert_eq!(name_at(Lang::Shell, sh, "# done"), Some("comment"));
        let py = "def f():\n    return \"a\"  # hi\n";
        assert_eq!(name_at(Lang::Python, py, "def"), Some("keyword"));
        assert_eq!(name_at(Lang::Python, py, "\"a\""), Some("string"));
        assert_eq!(name_at(Lang::Python, py, "# hi"), Some("comment"));
    }

    #[test]
    fn colours_markdown_source_and_preserves_fenced_code() {
        for file in ["README.md", "notes.MD", "page.markdown"] {
            assert_eq!(Lang::from_path(Path::new(file)).name(), "Markdown");
        }
        let src = "# Notes\n\n- **Bold** and *italic* with [a link](https://example.org)\n> Try `go test` with café ☕\n\n```go\nfmt.Println(\"**literal**\")\n```\n\n## Back to Markdown\n";
        for (needle, role) in [
            ("Notes", "heading"),
            ("- ", "list"),
            ("Bold", "bold"),
            ("italic", "italic"),
            ("a link", "link"),
            ("https", "link"),
            (">", "quote"),
            ("go test", "code"),
            ("literal", "code"),
            ("Back", "heading"),
        ] {
            assert_eq!(
                name_at(Lang::Markdown, src, needle).unwrap_or_else(|| panic!("{needle}")),
                format!("markup.{role}"),
                "{needle}"
            );
        }
        assert_eq!(name_at(Lang::Markdown, src, "and"), None);
    }

    #[test]
    fn detects_configuration_files_by_name_and_extension() {
        for (file, label) in [
            ("ci.YML", "YAML"),
            ("settings.yaml", "YAML"),
            ("Cargo.lock", "TOML"),
            ("project.TOML", "TOML"),
            (".env", "Env"),
            ("dir/.env.local", "Env"),
            (".env.production", "Env"),
            ("app.env", "Env"),
            (".envrc", "Plain Text"),
            ("other.lock", "Plain Text"),
        ] {
            assert_eq!(Lang::from_path(Path::new(file)).name(), label, "{file}");
        }
    }

    #[test]
    fn yaml_keys_values_and_comments() {
        // Keys red, plain words in the text colour, numbers yellow;
        // apiVersion's and kind's values purple (#yaml-colours).
        let text = "apiVersion: v1\nkind: Service\nserver:\n  'host': café\n  port: 8080 # local\n  name: \"web\"\n  config: {enabled: true}\n  - TCP\n";
        for (needle, role) in [
            ("apiVersion", Some("tag")),
            ("v1", Some("constant")),
            ("Service", Some("constant")),
            ("server", Some("tag")),
            ("'host'", Some("tag")),
            ("café", None),
            (":", None),
            ("8080", Some("number.yaml")),
            ("#", Some("comment")),
            ("\"web\"", Some("string")),
            ("enabled", Some("tag")),
            ("true", Some("boolean")),
            ("TCP", None),
        ] {
            assert_eq!(name_at(Lang::Yaml, text, needle), role, "{needle}");
        }
    }

    #[test]
    fn helm_template_actions_in_yaml_are_coloured() {
        let text = "metadata:\n  labels:\n    {{- include \"app.labels\" . | nindent 4 }}\n";
        for (needle, role) in [
            ("metadata", Some("tag")),
            ("{{-", None),
            ("include", Some("attribute")),
            ("|", Some("operator")),
            ("\"app.labels\"", Some("string")),
            ("4 ", Some("number")),
        ] {
            assert_eq!(name_at(Lang::Yaml, text, needle), role, "{needle}");
        }
    }

    #[test]
    fn yaml_numbers_are_yellow_and_other_numbers_stay_purple() {
        let c = Colours::from_palette(&crate::settings::Palette::default());
        let of = |name| colour_of(capture_index(name), &c);
        assert_eq!(of("number.yaml"), c.yellow);
        assert_eq!(c.yellow, Color32::from_rgb(0xFF, 0xD8, 0x66));
        assert_eq!(of("number"), c.purple);
        assert_eq!(of("tag"), c.red);
    }

    #[test]
    fn toml_headers_are_distinct_from_assignment_keys() {
        let text = "[server.http]\nname = \"Café\"\nport = 8080 # local\n[[clients]]\n\"quoted key\" = true\nstart.date = 2025-02-01\n";
        for (needle, role) in [
            ("[", "constant"),
            ("http", "constant"),
            ("clients", "constant"),
            ("]]", "constant"),
            ("name", "property"),
            ("quoted", "property"),
            ("date", "property"),
            ("=", "punctuation"),
            ("Café", "string"),
            ("8080", "number"),
            ("#", "comment"),
            ("true", "constant"),
            ("2025", "constant"),
        ] {
            assert_eq!(name_at(Lang::Toml, text, needle), Some(role), "{needle}");
        }
    }

    #[test]
    fn env_quotes_escapes_references_and_comments() {
        let text = r#"# settings
export HOST = localhost
URL="café ${HOST}/#path" # trailing
LABEL='${RAW} # text'
LITERAL=\${ESCAPED}
EMPTY=
"#;
        for (needle, role) in [
            ("# settings", "comment"),
            ("export", "keyword"),
            ("HOST", "property"),
            ("=", "punctuation"),
            ("localhost", "string"),
            ("${HOST}", "variable.builtin"),
            ("#path", "string"),
            ("# trailing", "comment"),
            ("${RAW}", "string"),
            ("# text", "string"),
            ("${ESCAPED}", "string"),
            ("EMPTY", "property"),
        ] {
            assert_eq!(name_at(Lang::Env, text, needle), Some(role), "{needle}");
        }
    }

    #[test]
    fn go_module_files_are_known_by_name() {
        for file in ["go.mod", "app/go.sum", "go.work", "go.work.sum", "GO.MOD"] {
            assert_eq!(Lang::from_path(Path::new(file)), Lang::GoMod, "{file}");
        }
        assert_eq!(Lang::from_path(Path::new("x.mod")), Lang::Plain);
        assert_eq!(Lang::GoMod.name(), "Go Modules");
    }

    #[test]
    fn go_mod_colours_each_part() {
        let text = r#"// The shop.
module example.com/shop

go 1.23
toolchain go1.23.4

require (
	github.com/google/uuid v1.6.0
	golang.org/x/sync v0.6.0 // indirect
)

replace example.com/lib v1.0.0 => ../lib
exclude golang.org/x/net v0.0.0-20240101000000-abcdef123456
retract "v1.0.1"
"#;
        for (needle, role) in [
            ("// The shop.", "comment"),
            ("module", "keyword"),
            ("example.com/shop", "type"),
            ("go 1", "keyword"),
            ("1.23\n", "number"),
            ("toolchain", "keyword"),
            ("go1.23.4", "number"),
            ("require", "keyword"),
            ("(", "punctuation"),
            ("github.com/google/uuid", "type"),
            ("v1.6.0", "number"),
            ("// indirect", "comment"),
            ("replace", "keyword"),
            ("=>", "operator"),
            ("../lib", "string"),
            ("v0.0.0-2024", "number"),
            ("\"v1.0.1\"", "string"),
        ] {
            assert_eq!(name_at(Lang::GoMod, text, needle), Some(role), "{needle:?}");
        }
    }

    #[test]
    fn go_sum_dims_the_hashes() {
        let text = "golang.org/x/text v0.14.0 h1:ScX5w1eTa3QqT8oi6+ziP7dTV1S2+ALU0bI+0zXKWiQ=\ngolang.org/x/text v0.14.0/go.mod h1:18ZOQIKpY8NJVqYksKHtTdi31H5itFRjB5/qKTNYzSU=\n";
        assert_eq!(name_at(Lang::GoMod, text, "golang.org"), Some("type"));
        assert_eq!(name_at(Lang::GoMod, text, "v0.14.0/go.mod"), Some("number"));
        assert_eq!(name_at(Lang::GoMod, text, "h1:Sc"), Some("comment"));
    }

    #[test]
    fn go_work_uses_are_paths() {
        let text = "go 1.23\n\nuse (\n\t./api\n\t./web\n)\n";
        assert_eq!(name_at(Lang::GoMod, text, "use"), Some("keyword"));
        assert_eq!(name_at(Lang::GoMod, text, "./api"), Some("string"));
    }

    #[test]
    fn makefiles_are_known_by_name_and_extension() {
        for file in [
            "Makefile",
            "x/makefile",
            "GNUmakefile",
            "rules.mk",
            "a/B.MK",
        ] {
            assert_eq!(
                Lang::from_path(Path::new(file)).name(),
                "Makefile",
                "{file}"
            );
        }
        assert_eq!(Lang::from_path(Path::new("Makefile.md")), Lang::Markdown);
        assert_eq!(Lang::from_path(Path::new("notmakefile")), Lang::Plain);
    }

    /// Each `needle` in `text` has the colour named beside it.
    fn make_is(text: &str, want: &[(&str, Option<&str>)]) {
        for (needle, role) in want {
            assert_eq!(
                name_at(Lang::Make, text, needle),
                *role,
                "{needle} in {text}"
            );
        }
    }

    #[test]
    fn makefile_rules_variables_directives_and_comments() {
        let text = "\
# Settings \\
  still a comment
GO ?= go
export LEVEL := high # why
FILES = $(wildcard src/$(GO)/*.go) \\
  more.go
include common.mk

.PHONY: build
build app::= $(FILES) other | dirs ## Build it
";
        make_is(
            text,
            &[
                ("# Settings", Some("comment")),
                ("still", Some("comment")),
                ("GO ?", Some("constant")),
                ("?=", Some("operator")),
                ("go\n", Some("string")),
                ("export", Some("keyword")),
                ("LEVEL", Some("constant")),
                ("high", Some("string")),
                ("# why", Some("comment")),
                ("wildcard", Some("function.builtin")),
                ("src/", Some("string")),
                ("$(GO)", Some("variable.builtin")),
                ("more.go", Some("string")),
                ("include", Some("keyword")),
                ("common.mk", Some("string")),
            ],
        );
        let text =
            ".PHONY: build\nbuild app: $(FILES) other | dirs ## Build it\n%.o: %.c ; cc $<\n";
        make_is(
            text,
            &[
                (".PHONY", Some("keyword")),
                (":", Some("punctuation")),
                ("build\n", Some("variable.parameter")),
                ("build app", Some("function")),
                ("app", Some("function")),
                ("$(FILES)", Some("variable.builtin")),
                ("other", Some("variable.parameter")),
                ("|", Some("punctuation")),
                ("dirs", Some("variable.parameter")),
                ("## Build", Some("comment")),
                ("%.o", Some("function")),
                ("%.c", Some("variable.parameter")),
                ("cc", None),
                ("$<", Some("variable.builtin")),
            ],
        );
    }

    #[test]
    fn makefile_recipes_keep_to_references_strings_and_comments() {
        let text =
            "run:\n\t@echo \"hi $(NAME)\" don't $@ $$HOME # note\n\t-rm a:b x=1 \\\n\t  $(DIR)\n";
        make_is(
            text,
            &[
                ("@echo", Some("operator")),
                ("echo", None),
                ("\"hi", Some("string")),
                ("$(NAME)", Some("variable.builtin")),
                ("don't", None),
                ("$@", Some("variable.builtin")),
                ("$$HOME", Some("variable.builtin")),
                ("# note", Some("comment")),
                ("-rm", Some("operator")),
                ("a:b", None),
                ("x=1", None),
                ("$(DIR)", Some("variable.builtin")),
            ],
        );
    }

    #[test]
    fn makefile_conditionals_defines_and_target_variables() {
        let text = "\
ifeq ($(OS),Windows_NT)
X=1
else ifdef DEBUG
endif
override FLAGS += -x
debug: FLAGS = -g
define help
a: b = c $(X)
endef
after: dep
$(eval $(call tmpl,one))
url = http://a#b \\# c
";
        make_is(
            text,
            &[
                ("ifeq", Some("keyword")),
                ("$(OS)", Some("variable.builtin")),
                ("X=1", Some("constant")),
                ("else", Some("keyword")),
                ("ifdef", Some("keyword")),
                ("DEBUG", Some("constant")),
                ("endif", Some("keyword")),
                ("override", Some("keyword")),
                ("FLAGS +", Some("constant")),
                ("+=", Some("operator")),
                ("debug", Some("function")),
                ("FLAGS = -g", Some("constant")),
                ("-g", Some("string")),
                ("define", Some("keyword")),
                ("help", Some("constant")),
                ("a: b", None),
                ("$(X)", Some("variable.builtin")),
                ("endef", Some("keyword")),
                ("after", Some("function")),
                ("dep", Some("variable.parameter")),
                ("eval", Some("function.builtin")),
                ("http", Some("string")),
                ("#b", Some("comment")),
            ],
        );
        // Words that start a directive can still be targets and variables.
        make_is(
            "include: x\nexport = 1\n",
            &[("include", Some("function")), ("export", Some("constant"))],
        );
    }

    #[test]
    fn unfinished_and_odd_makefiles_are_safe() {
        for text in [
            "",
            "\t",
            "$",
            "a: $(",
            "x = $(shell $(",
            "\\",
            "a:\n\t'é $(é) $é\n",
            "define\n",
            "endef",
            "a = \\\r\n b\r\n",
            ":",
            "=",
            "é: ü = $$",
        ] {
            let spans = spans(Lang::Make, text);
            // Slicing also checks that no range cuts a character in two.
            assert!(spans.iter().all(|(r, _)| !text[r.clone()].is_empty()));
            assert!(spans.windows(2).all(|w| w[0].0.end <= w[1].0.start));
        }
        let deep = "x = ".to_owned() + &"$(if ".repeat(50_000) + &")".repeat(50_000);
        spans(Lang::Make, &deep);
        spans(Lang::Make, &("x = ".to_owned() + &"$(".repeat(200_000)));
    }

    #[test]
    fn colours_go() {
        let src = "package main\n// hi\nfunc main() { s := \"x\" }\n";
        assert_eq!(name_at(Lang::Go, src, "func"), Some("keyword"));
        assert_eq!(name_at(Lang::Go, src, "// hi"), Some("comment"));
        assert_eq!(name_at(Lang::Go, src, "\"x\""), Some("string"));
        assert_eq!(name_at(Lang::Go, src, "main()"), Some("function"));
    }

    #[test]
    fn colours_html_and_embedded_css() {
        let src = "<div class=\"a\"><style>p { color: red; }</style></div>";
        assert_eq!(name_at(Lang::Html, src, "div"), Some("tag"));
        assert_eq!(name_at(Lang::Html, src, "class"), Some("attribute"));
        assert_eq!(name_at(Lang::Html, src, "color"), Some("property"));
    }

    #[test]
    fn spans_cover_the_whole_text() {
        let src = "package main\n\nfunc f(a int) int { return a + 1 }\n";
        let joined: String = spans(Lang::Go, src)
            .iter()
            .map(|(r, _)| &src[r.clone()])
            .collect();
        assert_eq!(joined, src);
    }
}
