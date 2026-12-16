//! Completions and go-to-definition in HTML and Go templates (#13), from
//! the project index: `class="…"` from CSS, `hx-get="…"` (and the other
//! request attributes) from Go routes, `{{template "…"}}` from template
//! definitions, and HTMX attribute names and keyword values from a
//! built-in list.
//!
//! Everything here reads text around the caret; nothing parses the whole
//! document.

use std::path::PathBuf;

use ropey::Rope;

use super::completion::{Item, Suggestions};
use crate::index::{Index, Kind};

/// Which suggestions are on (Settings › Languages).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub classes: bool,
    pub htmx: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            classes: true,
            htmx: true,
        }
    }
}

/// Where the caret is.
#[derive(Debug, PartialEq, Eq)]
enum Context {
    /// In an attribute's quoted value: the attribute name, where the value
    /// starts, and the quote character.
    Value { attr: String, start: usize },
    /// Typing an attribute name in a tag (from where the name starts).
    AttrName { start: usize },
    /// `{{template "` or `{{block "`: where the name starts.
    TemplateName { start: usize },
}

/// How far back to look for the start of an attribute or action.
const LOOK_BACK: usize = 2000;

fn context(text: &Rope, offset: usize) -> Option<Context> {
    let from = offset.saturating_sub(LOOK_BACK);
    let before: Vec<char> = text.slice(from..offset).chars().collect();
    // Back to the nearest quote, unless a tag boundary comes first.
    let mut i = before.len();
    while i > 0 {
        let c = before[i - 1];
        if c == '"' || c == '\'' {
            let quote = i - 1;
            // `name="`: a value opening. Otherwise it was a closing quote.
            let mut j = quote;
            while j > 0 && before[j - 1].is_whitespace() {
                j -= 1;
            }
            if j > 0 && before[j - 1] == '=' {
                let mut k = j - 1;
                while k > 0 && before[k - 1].is_whitespace() {
                    k -= 1;
                }
                let end = k;
                while k > 0 && is_attr_char(before[k - 1]) {
                    k -= 1;
                }
                if k < end {
                    let attr: String = before[k..end].iter().collect();
                    return Some(Context::Value {
                        attr: attr.to_ascii_lowercase(),
                        start: from + quote + 1,
                    });
                }
            }
            // `{{template "` / `{{- block "`.
            let head: String = before[..quote].iter().collect();
            let trimmed = head.trim_end();
            for keyword in ["template", "block"] {
                if let Some(rest) = trimmed.strip_suffix(keyword)
                    && rest.trim_end().trim_end_matches('-').ends_with("{{")
                {
                    return Some(Context::TemplateName {
                        start: from + quote + 1,
                    });
                }
            }
            break;
        }
        if c == '>' || c == '<' || c == '\n' && i < before.len().saturating_sub(200) {
            break;
        }
        i -= 1;
    }
    // An attribute name being typed inside a tag.
    let mut start = before.len();
    while start > 0 && is_attr_char(before[start - 1]) {
        start -= 1;
    }
    if start == before.len() || start == 0 || !before[start - 1].is_whitespace() {
        return None;
    }
    let mut k = start;
    while k > 0 {
        match before[k - 1] {
            '<' => {
                return Some(Context::AttrName {
                    start: from + start,
                });
            }
            '>' | '"' | '\'' => return None,
            _ => k -= 1,
        }
    }
    None
}

fn is_attr_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | ':' | '@' | '.' | '_')
}

const HX_ATTRIBUTES: &[&str] = &[
    "hx-get",
    "hx-post",
    "hx-put",
    "hx-patch",
    "hx-delete",
    "hx-target",
    "hx-swap",
    "hx-swap-oob",
    "hx-trigger",
    "hx-select",
    "hx-select-oob",
    "hx-boost",
    "hx-push-url",
    "hx-replace-url",
    "hx-vals",
    "hx-vars",
    "hx-headers",
    "hx-include",
    "hx-indicator",
    "hx-confirm",
    "hx-prompt",
    "hx-params",
    "hx-encoding",
    "hx-ext",
    "hx-on",
    "hx-disable",
    "hx-disabled-elt",
    "hx-disinherit",
    "hx-inherit",
    "hx-history",
    "hx-history-elt",
    "hx-preserve",
    "hx-request",
    "hx-sync",
    "hx-validate",
];

/// Attributes whose value is a URL in the app.
const HX_URLS: &[&str] = &["hx-get", "hx-post", "hx-put", "hx-patch", "hx-delete"];

/// Keyword values for HTMX attributes.
fn hx_keywords(attr: &str) -> &'static [&'static str] {
    match attr {
        "hx-swap" | "hx-swap-oob" => &[
            "innerHTML",
            "outerHTML",
            "textContent",
            "beforebegin",
            "afterbegin",
            "beforeend",
            "afterend",
            "delete",
            "none",
            "transition:true",
            "swap:",
            "settle:",
            "scroll:top",
            "scroll:bottom",
            "show:top",
            "show:bottom",
            "focus-scroll:true",
        ],
        "hx-trigger" => &[
            "click",
            "change",
            "submit",
            "input",
            "keyup",
            "keydown",
            "load",
            "revealed",
            "intersect",
            "every",
            "once",
            "changed",
            "delay:",
            "throttle:",
            "from:",
            "target:",
            "consume",
            "queue:",
        ],
        "hx-target" | "hx-include" | "hx-indicator" | "hx-disabled-elt" => {
            &["this", "closest", "find", "next", "previous", "body"]
        }
        "hx-boost" | "hx-push-url" | "hx-replace-url" | "hx-preserve" | "hx-validate"
        | "hx-history" => &["true", "false"],
        "hx-params" => &["*", "none", "not"],
        "hx-encoding" => &["multipart/form-data"],
        "hx-sync" => &[
            "drop",
            "abort",
            "replace",
            "queue",
            "queue first",
            "queue last",
            "queue all",
        ],
        _ => &[],
    }
}

/// The run of non-space characters before `offset`, back to `start`.
fn token_start(text: &Rope, start: usize, offset: usize) -> usize {
    let mut at = offset;
    while at > start && !text.char(at - 1).is_whitespace() {
        at -= 1;
    }
    at
}

/// Where a class comes from: its file relative to the project, and how
/// many other files also define it ("site.css +2").
fn location(files: &[&std::path::Path], root: Option<&std::path::Path>) -> Option<String> {
    let first = files.first()?;
    let shown = root
        .and_then(|r| first.strip_prefix(r).ok())
        .unwrap_or(first)
        .to_string_lossy()
        .into_owned();
    Some(match files.len() {
        1 => shown,
        n => format!("{shown} +{}", n - 1),
    })
}

fn item(text: &str, detail: &'static str, signature: Option<String>) -> Item {
    Item {
        origin: None,
        external: false,
        additional_edits: Vec::new(),
        location: None,
        text: text.to_owned(),
        signature,
        detail,
    }
}

/// Suggestions at `offset`, or None when the caret isn't somewhere these
/// apply (the editor then falls back to its word list).
pub fn complete(
    text: &Rope,
    offset: usize,
    index: &Index,
    options: Options,
    root: Option<&std::path::Path>,
) -> Option<Suggestions> {
    let ctx = context(text, offset)?;
    let mut items = Vec::new();
    let fragment;
    match ctx {
        Context::Value { attr, start } if attr == "class" && options.classes => {
            let from = token_start(text, start, offset);
            fragment = from..offset;
            let prefix = text.slice(fragment.clone()).to_string();
            if prefix.contains("{{") {
                return None;
            }
            let files = index.files_by_name(Kind::CssClass);
            for s in index.names(Kind::CssClass) {
                if s.name.starts_with(&prefix) && s.name != prefix {
                    let mut class = item(&s.name, "class", None);
                    class.location = files.get(s.name.as_str()).and_then(|f| location(f, root));
                    items.push(class);
                }
            }
        }
        Context::Value { attr, start } if options.htmx && HX_URLS.contains(&attr.as_str()) => {
            fragment = start..offset;
            let prefix = text.slice(fragment.clone()).to_string();
            if prefix.contains("{{") {
                return None;
            }
            let want = attr.trim_start_matches("hx-").to_ascii_uppercase();
            let mut routes = index.names(Kind::Route);
            // Routes for this method first, then any-method ones, then the
            // rest (a stable sort keeps them alphabetical within each).
            routes.sort_by_key(|s| match s.detail.as_deref() {
                Some(d) if d == want => 0,
                None => 1,
                Some(_) => 2,
            });
            for s in routes {
                if s.name.starts_with(&prefix) && s.name != prefix {
                    items.push(item(&s.name, "route", None));
                }
            }
        }
        Context::Value { attr, start } if options.htmx && attr.starts_with("hx-") => {
            let from = token_start(text, start, offset);
            fragment = from..offset;
            let prefix = text.slice(fragment.clone()).to_string();
            for word in hx_keywords(&attr) {
                if word.starts_with(&prefix) && *word != prefix {
                    items.push(item(word, "htmx", None));
                }
            }
        }
        Context::AttrName { start } if options.htmx => {
            fragment = start..offset;
            let prefix = text.slice(fragment.clone()).to_string();
            if prefix.is_empty() || !"hx-".starts_with(&prefix[..prefix.len().min(3)]) {
                return None;
            }
            for name in HX_ATTRIBUTES {
                if name.starts_with(&prefix) && *name != prefix {
                    items.push(item(name, "htmx", None));
                }
            }
        }
        Context::TemplateName { start } => {
            fragment = start..offset;
            let prefix = text.slice(fragment.clone()).to_string();
            for s in index.names(Kind::Template) {
                if s.name.starts_with(&prefix) && s.name != prefix {
                    items.push(item(&s.name, "template", None));
                }
            }
        }
        _ => return None,
    }
    Some(Suggestions { fragment, items })
}

/// The quoted value (or class name) around `offset`, and what kind of
/// index entry it names, for ⌘-click.
fn target(text: &Rope, offset: usize) -> Option<(Kind, String)> {
    let ctx = context(text, offset)?;
    // The value ends at the closing quote.
    let end_of_value = |start: usize| {
        let mut end = offset;
        while end < text.len_chars() && !matches!(text.char(end), '"' | '\'' | '\n') {
            end += 1;
        }
        let _ = start;
        end
    };
    match ctx {
        Context::Value { attr, start } if attr == "class" => {
            let from = token_start(text, start, offset);
            let mut to = offset;
            while to < text.len_chars()
                && !text.char(to).is_whitespace()
                && !matches!(text.char(to), '"' | '\'')
            {
                to += 1;
            }
            let name = text.slice(from..to).to_string();
            (!name.is_empty()).then_some((Kind::CssClass, name))
        }
        Context::Value { attr, start } if HX_URLS.contains(&attr.as_str()) => {
            let end = end_of_value(start);
            let value = text.slice(start..end).to_string();
            // `/orders?x=1` → `/orders`.
            let path = value
                .split(['?', '#'])
                .next()
                .unwrap_or_default()
                .to_owned();
            (!path.is_empty()).then_some((Kind::Route, path))
        }
        Context::TemplateName { start } => {
            let end = end_of_value(start);
            let name = text.slice(start..end).to_string();
            (!name.is_empty()).then_some((Kind::Template, name))
        }
        _ => None,
    }
}

/// Where the thing under `offset` is defined: (file, 0-based line).
pub fn definition(text: &Rope, offset: usize, index: &Index) -> Option<(PathBuf, usize)> {
    let (kind, name) = target(text, offset)?;
    let found = index.find(kind, &name).or_else(|| {
        // Routes with parameters: `/orders/12` matches `/orders/{id}`.
        (kind == Kind::Route).then(|| {
            index
                .names(Kind::Route)
                .into_iter()
                .find(|s| route_matches(&s.name, &name))
        })?
    })?;
    Some((found.path.clone(), found.line))
}

/// Does a concrete path match a route pattern with `{param}` or `:param`
/// segments?
fn route_matches(pattern: &str, path: &str) -> bool {
    let p: Vec<&str> = pattern.trim_end_matches('/').split('/').collect();
    let q: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    p.len() == q.len()
        && p.iter().zip(&q).all(|(a, b)| {
            a == b || a.starts_with('{') || a.starts_with(':') || (b.starts_with("{{"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{Index, Update, scan_text};
    use std::path::Path;

    fn index() -> Index {
        let mut index = Index::default();
        let files = [
            ("/p/site.css", ".btn {}\n.btn-primary {}\n.card {}"),
            (
                "/p/main.go",
                "package main\nfunc main() {\n\thttp.HandleFunc(\"/orders\", orders)\n\tmux.HandleFunc(\"GET /orders/{id}\", order)\n}",
            ),
            ("/p/card.gohtml", "{{define \"card\"}}<div></div>{{end}}"),
            ("/p/theme/extra.css", ".card {}"),
        ];
        index.apply(Update {
            files: files
                .iter()
                .map(|(p, t)| (PathBuf::from(p), scan_text(Path::new(p), t)))
                .collect(),
            removed: vec![],
        });
        index
    }

    /// Complete at `|` in `marked`.
    fn at(marked: &str) -> Option<(String, Vec<String>)> {
        let offset = marked.chars().position(|c| c == '|').unwrap();
        let text = Rope::from_str(&marked.replace('|', ""));
        let s = complete(&text, offset, &index(), Options::default(), None)?;
        Some((
            text.slice(s.fragment).to_string(),
            s.items.into_iter().map(|i| i.text).collect(),
        ))
    }

    #[test]
    fn classes_show_the_file_they_come_from() {
        let marked = r#"<div class="|">"#;
        let offset = marked.chars().position(|c| c == '|').unwrap();
        let text = Rope::from_str(&marked.replace('|', ""));
        let located = |root: Option<&Path>| {
            complete(&text, offset, &index(), Options::default(), root)
                .unwrap()
                .items
                .into_iter()
                .map(|i| (i.text, i.location.unwrap_or_default()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            located(Some(Path::new("/p"))),
            [
                ("btn".to_owned(), "site.css".to_owned()),
                ("btn-primary".into(), "site.css".into()),
                // Defined twice: the first file, and how many more.
                ("card".into(), "site.css +1".into()),
            ]
        );
        // Without a project folder, the whole path.
        assert_eq!(located(None)[0].1, "/p/site.css");
    }

    #[test]
    fn classes_complete_the_word_being_typed_keeping_the_others() {
        assert_eq!(
            at(r#"<button class="wide bt|">"#),
            Some(("bt".into(), vec!["btn".into(), "btn-primary".into()]))
        );
        assert_eq!(at(r#"<div class="|">"#).unwrap().1.len(), 3);
        assert!(at(r#"<div id="bt|">"#).is_none(), "only in class");
        assert!(at(r#"<div class="a"> bt|"#).is_none(), "outside the value");
    }

    #[test]
    fn htmx_urls_come_from_go_routes() {
        let (fragment, items) = at(r#"<button hx-get="/|">"#).unwrap();
        assert_eq!(fragment, "/");
        assert_eq!(items, ["/orders/{id}", "/orders"], "GET routes first");
        let (_, items) = at(r#"<form hx-post="/or|">"#).unwrap();
        assert!(items.contains(&"/orders".to_owned()));
    }

    #[test]
    fn htmx_attributes_and_keywords() {
        let (fragment, items) = at("<button hx-sw|").unwrap();
        assert_eq!(fragment, "hx-sw");
        assert_eq!(items, ["hx-swap", "hx-swap-oob"]);
        let (_, items) = at(r#"<div hx-swap="out|">"#).unwrap();
        assert_eq!(items, ["outerHTML"]);
        let (_, items) = at(r#"<div hx-trigger="load, cl|">"#).unwrap();
        assert_eq!(items, ["click"]);
        assert!(at("<div clas|").is_none(), "only hx- names");
    }

    #[test]
    fn template_names() {
        let (fragment, items) = at(r#"{{template "ca| ."}}"#).unwrap();
        assert_eq!(fragment, "ca");
        assert_eq!(items, ["card"]);
        assert!(at(r#"{{- block "c|"#).is_some());
        assert!(at(r#"{{printf "c|"#).is_none());
    }

    #[test]
    fn options_turn_sources_off() {
        let text = Rope::from_str(r#"<b class="bt" hx-get="/">"#);
        let off = Options {
            classes: false,
            htmx: false,
        };
        assert!(complete(&text, 12, &index(), off, None).is_none());
        assert!(complete(&text, 23, &index(), off, None).is_none());
    }

    #[test]
    fn definitions_for_classes_routes_and_templates() {
        let idx = index();
        let def = |marked: &str| {
            let offset = marked.chars().position(|c| c == '|').unwrap();
            let text = Rope::from_str(&marked.replace('|', ""));
            definition(&text, offset, &idx)
        };
        assert_eq!(
            def(r#"<b class="wide bt|n-primary">"#),
            Some((PathBuf::from("/p/site.css"), 1))
        );
        assert_eq!(
            def(r#"<b hx-get="/ord|ers?page=2">"#),
            Some((PathBuf::from("/p/main.go"), 2))
        );
        assert_eq!(
            def(r#"<b hx-get="/orders/1|2">"#),
            Some((PathBuf::from("/p/main.go"), 3)),
            "parameter routes match concrete paths"
        );
        assert_eq!(
            def(r#"{{template "ca|rd" .}}"#),
            Some((PathBuf::from("/p/card.gohtml"), 0))
        );
        assert_eq!(def(r#"<b class="nope|">"#), None);
    }
}
