//! The project index (#13): CSS classes, Go HTTP routes and Go template
//! names, for completions and go-to-definition in HTML and templates.
//!
//! Built like the bookmarks index (#21): a background scanner walks the
//! project with `project_files` (same skip rules), re-reads only changed
//! files, notices deleted ones, and keeps a cache in
//! `.acky/cache/index.toml` so a reopened project has results at once. Open
//! tabs override the disk for their files, so unsaved edits count.
//!
//! Parsing is deliberately light (patterns, not full grammars): it only
//! needs names and lines.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, RwLock};

use regex::Regex;

use crate::project_files::{self, Stamp};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    /// `.name` in a CSS file or a `<style>` block.
    CssClass,
    Package,
    Function,
    Method,
    Variable,
    Constant,
    Type,
    /// A route registered in Go code (`http.HandleFunc("/x", …)`, chi,
    /// echo, gin, Go 1.22 `"GET /x"` patterns).
    Route,
    /// `{{define "name"}}` or `{{block "name" …}}`.
    Template,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub kind: Kind,
    /// Class name, route path (`/orders/{id}`) or template name.
    pub name: String,
    /// For routes: the method, if the registration names one (`GET`).
    pub detail: Option<String>,
    pub path: PathBuf,
    /// 0-based.
    pub line: usize,
}

impl Kind {
    /// What to call it in a list.
    pub fn label(self) -> &'static str {
        match self {
            Kind::CssClass => "CSS class",
            Kind::Package => "package",
            Kind::Function => "function",
            Kind::Method => "method",
            Kind::Variable => "variable",
            Kind::Constant => "constant",
            Kind::Type => "type",
            Kind::Route => "route",
            Kind::Template => "template",
        }
    }
}

impl Kind {
    pub fn icon(self) -> &'static str {
        use egui_phosphor::regular as icon;
        match self {
            Kind::Function | Kind::Method => icon::FUNCTION,
            Kind::Type | Kind::Package => icon::CUBE,
            Kind::Variable | Kind::Constant => icon::HASH,
            Kind::Route => icon::SIGNPOST,
            Kind::Template => icon::CODE,
            Kind::CssClass => icon::PALETTE,
        }
    }
}

impl Symbol {
    /// Its name in a list: `Store.Get` for a method, `GET /orders` for a
    /// route. Always ends with `name`.
    pub fn title(&self) -> String {
        let before = match (self.kind, &self.detail) {
            (Kind::Method, Some(d)) => receiver(d).map(|r| format!("{r}.")),
            (Kind::Route, Some(verb)) => Some(format!("{verb} ")),
            _ => None,
        };
        before.unwrap_or_default() + &self.name
    }
}

/// `Store` in `func (s *Store[T]) Get(id int)`.
fn receiver(declaration: &str) -> Option<&str> {
    let (inside, _) = declaration.split_once('(')?.1.split_once(')')?;
    let ty = inside.split('[').next()?.split_whitespace().last()?;
    Some(ty.trim_start_matches('*'))
}

/// The ones worth going to, in file order: not the package clause, and each
/// CSS class where it's first used.
pub fn places(symbols: &[Symbol]) -> Vec<&Symbol> {
    let mut classes = std::collections::HashSet::new();
    let mut out: Vec<&Symbol> = symbols
        .iter()
        .filter(|s| s.kind != Kind::Package)
        .filter(|s| s.kind != Kind::CssClass || classes.insert(&s.name))
        .collect();
    out.sort_by_key(|s| s.line);
    out
}

/// The import path used on completions from the active Go package.
pub fn import_path(file: &Path) -> Option<String> {
    let dir = file.parent()?;
    for root in dir.ancestors() {
        if let Ok(manifest) = std::fs::read_to_string(root.join("go.mod")) {
            let module = manifest.lines().find_map(|line| {
                let mut words = line.split_whitespace();
                (words.next()? == "module")
                    .then(|| words.next())?
                    .map(|w| w.trim_matches('"'))
            })?;
            let subdir = dir.strip_prefix(root).ok()?;
            return Some(
                std::iter::once(module.to_owned())
                    .chain(subdir.iter().map(|s| s.to_string_lossy().into_owned()))
                    .collect::<Vec<_>>()
                    .join("/"),
            );
        }
    }
    dir.file_name().map(|s| s.to_string_lossy().into_owned())
}

/// Is `path` a file the index reads?
fn indexed(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("css" | "scss" | "less" | "go" | "html" | "htm" | "gohtml" | "tmpl" | "tpl")
    )
}

struct Patterns {
    css_class: Regex,
    style_block: Regex,
    define: Regex,
    /// `HandleFunc("…"`, `Handle("…"`, `.Get("…"`, `.GET("…"`, …
    route: Regex,
}

fn patterns() -> &'static Patterns {
    static P: std::sync::OnceLock<Patterns> = std::sync::OnceLock::new();
    P.get_or_init(|| Patterns {
        // A class selector (`.btn`, `a.link`); `0.5` is ruled out by
        // checking the char before the dot.
        css_class: Regex::new(r"\.(-?[_a-zA-Z][\w-]*)").unwrap(),
        style_block: Regex::new(r"(?is)<style[^>]*>(.*?)</style>").unwrap(),
        define: Regex::new(r#"\{\{-?\s*(?:define|block)\s+"([^"]+)""#).unwrap(),
        route: Regex::new(
            r#"\.(HandleFunc|Handle|Get|Post|Put|Patch|Delete|Head|Options|GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS|Any|Match|Route|Group)\(\s*"([^"]*)""#,
        )
        .unwrap(),
    })
}

/// Line number (0-based) of byte offset `at` in `text`.
fn line_of(text: &str, at: usize) -> usize {
    text[..at].bytes().filter(|b| *b == b'\n').count()
}

/// CSS text with comments and strings blanked (same length, same lines),
/// so `/* .x */` and `url("a.png")` don't produce classes.
fn strip_css(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut chars = css.chars().peekable();
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    while let Some(c) = chars.next() {
        if c == '/' && chars.peek() == Some(&'*') {
            out.push(' ');
            let mut prev = ' ';
            for c in chars.by_ref() {
                out.push(blank(c));
                if prev == '*' && c == '/' {
                    break;
                }
                prev = c;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            out.push(' ');
            for d in chars.by_ref() {
                out.push(blank(d));
                if d == c {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Classes defined in CSS (selectors only: declarations are skipped).
fn css_classes(css: &str, base_line: usize, path: &Path, out: &mut Vec<Symbol>) {
    let css = strip_css(css);
    let mut selector_start = 0;
    let bytes = css.as_bytes();
    let mut i = 0;
    // Selectors are the text before `{` at any depth that isn't inside a
    // declaration block (nested rules in SCSS start after `;` or `{`).
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                let selector = &css[selector_start..i];
                // `@media (…) {` isn't a selector.
                if !selector.trim_start().starts_with('@') {
                    for m in patterns().css_class.captures_iter(selector) {
                        let dot = m.get(0).unwrap().start();
                        if selector[..dot].ends_with(|c: char| c.is_ascii_digit()) {
                            continue;
                        }
                        let name = m.get(1).unwrap();
                        let at = selector_start + name.start();
                        out.push(Symbol {
                            kind: Kind::CssClass,
                            name: name.as_str().to_owned(),
                            detail: None,
                            path: path.to_path_buf(),
                            line: base_line + line_of(&css, at),
                        });
                    }
                }
                selector_start = i + 1;
            }
            b'}' => selector_start = i + 1,
            b';' => selector_start = i + 1,
            _ => {}
        }
        i += 1;
    }
}

// Read declarations from the syntax tree so comments, strings and local
// declarations never become package-level completions.
fn go_symbols(path: &Path, text: &str, out: &mut Vec<Symbol>) {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_go::LANGUAGE.into())
        .expect("Go grammar");
    let Some(tree) = parser.parse(text, None) else {
        return;
    };
    let mut cursor = tree.root_node().walk();
    for decl in tree.root_node().named_children(&mut cursor) {
        let mut record = |node: tree_sitter::Node, kind: Kind, name: tree_sitter::Node| {
            let end = node
                .child_by_field_name("body")
                .map_or(node.end_byte(), |n| n.start_byte());
            let declaration = &text[node.start_byte()..end];
            let declaration = if kind == Kind::Type {
                declaration.split('{').next().unwrap_or(declaration)
            } else {
                declaration
            };
            let detail = declaration.split_whitespace().collect::<Vec<_>>().join(" ");
            out.push(Symbol {
                kind,
                name: text[name.byte_range()].into(),
                detail: Some(if kind == Kind::Type {
                    format!("type {detail}")
                } else {
                    detail
                }),
                path: path.into(),
                line: name.start_position().row,
            });
        };
        match decl.kind() {
            "package_clause" => {
                if let Some(name) = decl.named_child(0) {
                    record(decl, Kind::Package, name);
                }
            }
            "function_declaration" | "method_declaration" => {
                if let Some(name) = decl.child_by_field_name("name") {
                    record(
                        decl,
                        if decl.kind() == "method_declaration" {
                            Kind::Method
                        } else {
                            Kind::Function
                        },
                        name,
                    );
                }
            }
            "var_declaration" | "const_declaration" => {
                let kind = if decl.kind() == "var_declaration" {
                    Kind::Variable
                } else {
                    Kind::Constant
                };
                let mut add_spec = |spec: tree_sitter::Node| {
                    for name in spec.children_by_field_name("name", &mut spec.walk()) {
                        if name.kind() == "identifier" && &text[name.byte_range()] != "_" {
                            let keyword = if kind == Kind::Variable {
                                "var"
                            } else {
                                "const"
                            };
                            let ty = spec
                                .child_by_field_name("type")
                                .map(|n| &text[n.byte_range()])
                                .unwrap_or("");
                            let name_text = &text[name.byte_range()];
                            out.push(Symbol {
                                kind,
                                name: name_text.into(),
                                path: path.into(),
                                line: name.start_position().row,
                                detail: Some(
                                    format!("{keyword} {name_text} {ty}").trim_end().to_owned(),
                                ),
                            });
                        }
                    }
                };
                for child in decl.named_children(&mut decl.walk()) {
                    if child.kind() == "var_spec_list" {
                        for spec in child.named_children(&mut child.walk()) {
                            add_spec(spec);
                        }
                    } else {
                        add_spec(child);
                    }
                }
            }
            "type_declaration" => {
                for spec in decl.named_children(&mut decl.walk()) {
                    if let Some(name) = spec.child_by_field_name("name") {
                        record(spec, Kind::Type, name);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Everything the index records in one file.
pub fn scan_text(path: &Path, text: &str) -> Vec<Symbol> {
    let p = patterns();
    let mut out = Vec::new();
    match path.extension().and_then(|e| e.to_str()) {
        Some("css" | "scss" | "less") => css_classes(text, 0, path, &mut out),
        Some("go") => {
            go_symbols(path, text, &mut out);
            for m in p.route.captures_iter(text) {
                let method = m.get(1).unwrap().as_str();
                let value = m.get(2).unwrap();
                let raw = value.as_str();
                // Go 1.22: "GET /orders/{id}" or "example.com/x".
                let (verb, route) = match raw.split_once(' ') {
                    Some((verb, rest)) if verb.chars().all(|c| c.is_ascii_uppercase()) => {
                        (Some(verb.to_owned()), rest.trim())
                    }
                    _ => (None, raw),
                };
                let detail = verb.or_else(|| {
                    let upper = method.to_ascii_uppercase();
                    (!matches!(
                        upper.as_str(),
                        "HANDLEFUNC" | "HANDLE" | "ANY" | "MATCH" | "ROUTE" | "GROUP"
                    ))
                    .then_some(upper)
                });
                if route.starts_with('/') {
                    out.push(Symbol {
                        kind: Kind::Route,
                        name: route.to_owned(),
                        detail,
                        path: path.to_path_buf(),
                        line: line_of(text, value.start()),
                    });
                }
            }
        }
        Some("html" | "htm" | "gohtml" | "tmpl" | "tpl") => {
            for m in p.style_block.captures_iter(text) {
                let css = m.get(1).unwrap();
                css_classes(css.as_str(), line_of(text, css.start()), path, &mut out);
            }
        }
        _ => {}
    }
    // Template definitions can live in any template file, and in Go
    // strings.
    if matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("html" | "htm" | "gohtml" | "tmpl" | "tpl" | "go")
    ) {
        for m in p.define.captures_iter(text) {
            let name = m.get(1).unwrap();
            out.push(Symbol {
                kind: Kind::Template,
                name: name.as_str().to_owned(),
                detail: None,
                path: path.to_path_buf(),
                line: line_of(text, name.start()),
            });
        }
    }
    out
}

/// What the project index records in one file: `scan_text`, plus, for a
/// template file, the template Go names after it (`ParseFiles`,
/// `ParseGlob` and `ParseFS` name each file's template by its base name).
pub fn scan_file(path: &Path, text: &str) -> Vec<Symbol> {
    let mut out = Vec::new();
    if matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("html" | "htm" | "gohtml" | "tmpl" | "tpl")
    ) && let Some(name) = path.file_name().and_then(|n| n.to_str())
    {
        out.push(Symbol {
            kind: Kind::Template,
            name: name.to_owned(),
            detail: None,
            path: path.to_path_buf(),
            line: 0,
        });
    }
    out.extend(scan_text(path, text));
    out
}

/// Every symbol in the project: from disk (the scanner) and from open
/// tabs, which win for their files.
#[derive(Default)]
pub struct Index {
    disk: HashMap<PathBuf, Vec<Symbol>>,
    buffers: HashMap<PathBuf, (u64, Vec<Symbol>)>,
    pub ready: bool,
    counts: std::sync::OnceLock<[usize; 5]>,
    /// Bumped whenever the symbols change.
    pub version: u64,
}

/// The index, shared with the editor's completion (read) and the
/// workspace (writes).
pub type Shared = Arc<RwLock<Index>>;

impl Index {
    fn changed(&mut self) {
        self.counts.take();
        self.version += 1;
    }

    pub fn apply(&mut self, update: Update) {
        if !update.removed.is_empty() || !update.files.is_empty() {
            self.changed();
        }
        for path in update.removed {
            self.disk.remove(&path);
        }
        for (path, symbols) in update.files {
            if symbols.is_empty() {
                self.disk.remove(&path);
            } else {
                self.disk.insert(path, symbols);
            }
        }
        self.ready = true;
    }

    /// An open tab's text, parsed again only when its version changes.
    pub fn set_buffer(&mut self, path: &Path, version: u64, text: impl FnOnce() -> String) {
        if !indexed(path) || self.buffers.get(path).is_some_and(|(v, _)| *v == version) {
            return;
        }
        self.changed();
        let symbols = scan_file(path, &text());
        self.buffers.insert(path.to_path_buf(), (version, symbols));
    }

    pub fn keep_buffers(&mut self, open: &[&Path]) {
        let before = self.buffers.len();
        self.buffers.retain(|p, _| open.contains(&p.as_path()));
        if self.buffers.len() != before {
            self.changed();
        }
    }

    /// Forget files under `from` (moved or deleted from the Project panel);
    /// the next scan reads them at their new paths.
    pub fn forget(&mut self, from: &Path) {
        self.changed();
        self.disk.retain(|p, _| !p.starts_with(from));
        self.buffers.retain(|p, _| !p.starts_with(from));
    }

    fn files(&self) -> impl Iterator<Item = (&PathBuf, &Vec<Symbol>)> {
        self.disk
            .iter()
            .filter(|(p, _)| !self.buffers.contains_key(*p))
            .chain(self.buffers.iter().map(|(p, (_, s))| (p, s)))
    }

    /// What there is to go to in one file, in order (#70).
    pub fn in_file(&self, path: &Path) -> Vec<&Symbol> {
        let open = self.buffers.get(path).map(|(_, s)| s);
        let symbols = open.or_else(|| self.disk.get(path));
        symbols.map_or_else(Vec::new, |s| places(s))
    }

    /// What there is to go to in the files under `root` (#70).
    pub fn in_project(&self, root: &Path) -> Vec<&Symbol> {
        self.files()
            .filter(|(path, _)| path.starts_with(root))
            .flat_map(|(_, symbols)| places(symbols))
            .collect()
    }

    pub fn counts(&self) -> [usize; 5] {
        *self.counts.get_or_init(|| {
            let mut counts = [0; 5];
            for (_, symbols) in self.files() {
                for s in symbols {
                    counts[match s.kind {
                        Kind::Function | Kind::Method => 0,
                        Kind::Type => 1,
                        Kind::CssClass => 2,
                        Kind::Route => 3,
                        Kind::Template => 4,
                        Kind::Package | Kind::Variable | Kind::Constant => continue,
                    }] += 1;
                }
            }
            counts
        })
    }

    pub fn package_symbols(&self, file: &Path) -> impl Iterator<Item = &Symbol> {
        let package = |symbols: &[Symbol]| {
            symbols
                .iter()
                .find(|s| s.kind == Kind::Package)
                .map(|s| s.name.clone())
        };
        let current = self
            .buffers
            .get(file)
            .map(|(_, s)| s)
            .or_else(|| self.disk.get(file))
            .and_then(|s| package(s));
        let test = file.to_string_lossy().ends_with("_test.go");
        self.files()
            .filter(move |(p, s)| {
                current.is_some()
                    && p.parent() == file.parent()
                    && (test || !p.to_string_lossy().ends_with("_test.go"))
                    && package(s) == current
            })
            .flat_map(|(_, s)| s.iter())
            .filter(|s| {
                matches!(
                    s.kind,
                    Kind::Function | Kind::Type | Kind::Variable | Kind::Constant
                )
            })
    }

    /// Symbols of `kind`, deduplicated by name (first by path then line).
    pub fn names(&self, kind: Kind) -> Vec<&Symbol> {
        let mut out: Vec<&Symbol> = self.all(kind).collect();
        out.sort_by(|a, b| {
            a.name
                .cmp(&b.name)
                .then(a.path.cmp(&b.path))
                .then(a.line.cmp(&b.line))
        });
        out.dedup_by(|a, b| a.name == b.name);
        out
    }

    /// Where `name` is defined (the first by path, then line).
    pub fn find(&self, kind: Kind, name: &str) -> Option<&Symbol> {
        self.all(kind)
            .filter(|s| s.name == name)
            .min_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)))
    }

    /// Every file defining each name of `kind`, sorted (#44).
    pub fn files_by_name(&self, kind: Kind) -> HashMap<&str, Vec<&Path>> {
        let mut out: HashMap<&str, Vec<&Path>> = HashMap::new();
        for s in self.all(kind) {
            out.entry(s.name.as_str()).or_default().push(&s.path);
        }
        for files in out.values_mut() {
            files.sort();
            files.dedup();
        }
        out
    }

    fn all(&self, kind: Kind) -> impl Iterator<Item = &Symbol> {
        self.disk
            .iter()
            .filter(|(p, _)| !self.buffers.contains_key(*p))
            .flat_map(|(_, s)| s)
            .chain(self.buffers.values().flat_map(|(_, s)| s))
            .filter(move |s| s.kind == kind)
    }
}

/// What changed on disk since the last scan.
#[derive(Debug, Default)]
pub struct Update {
    pub files: Vec<(PathBuf, Vec<Symbol>)>,
    pub removed: Vec<PathBuf>,
}

/// Scans on a background thread when asked. Dropping it stops the thread.
pub struct Scanner {
    requests: Sender<()>,
    results: Receiver<Update>,
    pub busy: Arc<std::sync::atomic::AtomicBool>,
}

impl Scanner {
    pub fn start(root: PathBuf, wake: impl Fn() + Send + 'static) -> Self {
        let (requests, rx) = mpsc::channel::<()>();
        let (tx, results) = mpsc::channel();
        let busy = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let scanning = busy.clone();
        std::thread::spawn(move || {
            let (mut stamps, mut known) = load_cache(&root);
            if !known.is_empty() {
                let cached = Update {
                    files: known.iter().map(|(p, s)| (p.clone(), s.clone())).collect(),
                    removed: Vec::new(),
                };
                if tx.send(cached).is_err() {
                    return;
                }
                wake();
            }

            while rx.recv().is_ok() {
                while rx.try_recv().is_ok() {}
                scanning.store(true, std::sync::atomic::Ordering::Relaxed);
                wake();
                let update = rescan(&root, &mut stamps);
                let changed = !update.files.is_empty() || !update.removed.is_empty();
                if changed {
                    for path in &update.removed {
                        known.remove(path);
                    }
                    for (path, symbols) in &update.files {
                        known.insert(path.clone(), symbols.clone());
                    }
                    save_cache(&root, &stamps, &known);
                }
                scanning.store(false, std::sync::atomic::Ordering::Relaxed);
                if tx.send(update).is_err() {
                    return;
                }
                wake();
            }
        });
        let scanner = Self {
            requests,
            results,
            busy,
        };
        scanner.request();
        scanner
    }

    pub fn request(&self) {
        let _ = self.requests.send(());
    }

    pub fn poll(&self) -> Vec<Update> {
        let mut out = Vec::new();
        loop {
            match self.results.try_recv() {
                Ok(u) => out.push(u),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return out,
            }
        }
    }
}

/// One scan: stat every file, read only new or changed ones.
pub fn rescan(root: &Path, stamps: &mut HashMap<PathBuf, Stamp>) -> Update {
    let mut update = Update::default();
    let mut seen = HashMap::new();
    for (path, stamp) in project_files::walk(root) {
        if !indexed(&path) {
            continue;
        }
        if stamps.get(&path) != Some(&stamp) {
            let symbols = project_files::read_text(&path)
                .map(|t| scan_file(&path, &t))
                .unwrap_or_default();
            update.files.push((path.clone(), symbols));
        }
        seen.insert(path, stamp);
    }
    update.removed = stamps
        .keys()
        .filter(|p| !seen.contains_key(*p))
        .cloned()
        .collect();
    *stamps = seen;
    update
}

/// Bump when parsing rules change, so old caches are ignored.
const CACHE_VERSION: u32 = 3;
const CACHE_FILE: &str = "index.toml";

#[derive(serde::Serialize, serde::Deserialize)]
struct Cache {
    version: u32,
    #[serde(default)]
    files: Vec<CachedFile>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedFile {
    path: String,
    stamp: Stamp,
    #[serde(default)]
    symbols: Vec<CachedSymbol>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedSymbol {
    kind: Kind,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
    line: usize,
}

type Known = HashMap<PathBuf, Vec<Symbol>>;

fn load_cache(root: &Path) -> (HashMap<PathBuf, Stamp>, Known) {
    let mut stamps = HashMap::new();
    let mut known = HashMap::new();
    let path = crate::project_dir::cache_path(root, CACHE_FILE);
    let Some(cache) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| toml::from_str::<Cache>(&t).ok())
        .filter(|c| c.version == CACHE_VERSION)
    else {
        return (stamps, known);
    };
    for file in cache.files {
        let path = root.join(&file.path);
        let symbols: Vec<Symbol> = file
            .symbols
            .into_iter()
            .map(|s| Symbol {
                kind: s.kind,
                name: s.name,
                detail: s.detail,
                path: path.clone(),
                line: s.line,
            })
            .collect();
        if !symbols.is_empty() {
            known.insert(path.clone(), symbols);
        }
        stamps.insert(path, file.stamp);
    }
    (stamps, known)
}

fn save_cache(root: &Path, stamps: &HashMap<PathBuf, Stamp>, known: &Known) {
    let mut files: Vec<CachedFile> = stamps
        .iter()
        .filter_map(|(path, stamp)| {
            let rel = path.strip_prefix(root).ok()?.to_string_lossy().into_owned();
            let symbols = known
                .get(path)
                .map(|ss| {
                    ss.iter()
                        .map(|s| CachedSymbol {
                            kind: s.kind,
                            name: s.name.clone(),
                            detail: s.detail.clone(),
                            line: s.line,
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(CachedFile {
                path: rel,
                stamp: *stamp,
                symbols,
            })
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let cache = Cache {
        version: CACHE_VERSION,
        files,
    };
    if let (Ok(text), Ok(file)) = (
        toml::to_string(&cache),
        crate::project_dir::cache_file(root, CACHE_FILE),
    ) {
        let _ = crate::project_dir::write_atomic(&file, &text);
    }
}

/// The workspace's index: the scanner and the shared results.
pub struct ProjectIndex {
    pub scanner: Scanner,
    pub shared: Shared,
}

impl ProjectIndex {
    pub fn new(root: &Path, ctx: &egui::Context) -> Self {
        let ctx = ctx.clone();
        Self {
            scanner: Scanner::start(root.to_path_buf(), move || ctx.request_repaint()),
            shared: Shared::default(),
        }
    }

    /// Take finished scans.
    pub fn poll(&self) {
        let updates = self.scanner.poll();
        if updates.is_empty() {
            return;
        }
        if let Ok(mut index) = self.shared.write() {
            for update in updates {
                index.apply(update);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn names(symbols: &[Symbol], kind: Kind) -> Vec<String> {
        symbols
            .iter()
            .filter(|s| s.kind == kind)
            .map(|s| s.name.clone())
            .collect()
    }

    #[test]
    fn css_classes_come_from_selectors_only() {
        let css = "\
/* .commented { } */
.btn, .btn-primary:hover { color: red; width: 0.5em; }
a.link > .icon::before { content: \".not-a-class\"; }
@media (max-width: 600px) {
  .wide { margin: 1.5rem; }
}
";
        let s = scan_text(Path::new("site.css"), css);
        assert_eq!(
            names(&s, Kind::CssClass),
            ["btn", "btn-primary", "link", "icon", "wide"]
        );
        assert_eq!(s[0].line, 1);
        assert_eq!(s.last().unwrap().line, 4);
    }

    #[test]
    fn style_blocks_and_template_names_in_html() {
        let html = "<html>\n<style>\n  .card { }\n</style>\n{{define \"card\"}}<div></div>{{end}}\n{{- block \"footer\" .}}{{end}}\n";
        let s = scan_text(Path::new("index.gohtml"), html);
        assert_eq!(names(&s, Kind::CssClass), ["card"]);
        assert_eq!(s[0].line, 2);
        assert_eq!(names(&s, Kind::Template), ["card", "footer"]);
        assert_eq!(s[1].line, 4);
    }

    #[test]
    fn every_template_file_is_a_template_named_after_the_file() {
        for file in [
            "views/orders.gohtml",
            "views/orders.html",
            "views/orders.htm",
            "views/orders.tmpl",
            "views/orders.html.tmpl",
        ] {
            let s = scan_file(Path::new(file), "<h1>Orders</h1>\n");
            let name = Path::new(file).file_name().unwrap().to_str().unwrap();
            assert_eq!(names(&s, Kind::Template), [name], "{file}");
            assert_eq!(s[0].line, 0);
        }
        let s = scan_file(
            Path::new("layout.gohtml"),
            "{{define \"card\"}}{{end}}\n",
        );
        assert_eq!(names(&s, Kind::Template), ["layout.gohtml", "card"]);
        for file in ["main.go", "site.css"] {
            let s = scan_file(Path::new(file), "{{define \"card\"}}{{end}}");
            assert!(
                !names(&s, Kind::Template).contains(&file.to_string()),
                "{file} is not a template file"
            );
        }
    }

    #[test]
    fn go_routes_from_net_http_chi_echo_and_go_1_22_patterns() {
        let go = r#"package main

func routes(mux *http.ServeMux, r chi.Router, e *echo.Echo) {
	http.HandleFunc("/orders", orders)
	mux.HandleFunc("GET /orders/{id}", order)
	r.Post("/orders", create)
	e.GET("/health", health)
	fmt.Printf("/not/a/route")
}
"#;
        let s = scan_text(Path::new("main.go"), go);
        let routes: Vec<(String, Option<String>, usize)> = s
            .iter()
            .filter(|s| s.kind == Kind::Route)
            .map(|s| (s.name.clone(), s.detail.clone(), s.line))
            .collect();
        assert_eq!(
            routes,
            [
                ("/orders".into(), None, 3),
                ("/orders/{id}".into(), Some("GET".into()), 4),
                ("/orders".into(), Some("POST".into()), 5),
                ("/health".into(), Some("GET".into()), 6),
            ]
        );
    }

    #[test]
    fn open_tabs_override_disk_and_names_dedupe() {
        let mut index = Index::default();
        index.apply(Update {
            files: vec![(
                PathBuf::from("/p/a.css"),
                scan_text(Path::new("/p/a.css"), ".old {}\n.btn {}"),
            )],
            removed: vec![],
        });
        index.set_buffer(Path::new("/p/a.css"), 1, || {
            ".new {}\n.btn {}\n.btn:hover {}".into()
        });
        let classes: Vec<&str> = index
            .names(Kind::CssClass)
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(classes, ["btn", "new"]);
        assert_eq!(index.find(Kind::CssClass, "btn").unwrap().line, 1);
        index.keep_buffers(&[]);
        assert!(index.find(Kind::CssClass, "old").is_some(), "back to disk");
    }

    #[test]
    fn symbols_to_go_to_in_a_file_and_in_the_project() {
        let mut index = Index::default();
        let go = "package shop\n\nvar limit = 5\n\ntype Store[T any] struct{}\n\n\
            func (s *Store[T]) Get(id int) {}\n\nfunc (Store) List() {}\n\n\
            func routes() {\n\tmux.HandleFunc(\"GET /shop\", nil)\n}\n\nfunc last() {}\n";
        let css = ".b {}\n.a {}\n.b:hover {}\n";
        index.set_buffer(Path::new("/p/shop.go"), 1, || go.into());
        index.set_buffer(Path::new("/p/shop.css"), 1, || css.into());
        index.set_buffer(Path::new("/elsewhere/lib.go"), 1, || {
            "package lib\nvar x = 1\n".into()
        });
        let titles =
            |symbols: Vec<&Symbol>| -> Vec<String> { symbols.iter().map(|s| s.title()).collect() };
        // In file order, with routes where they are; not the package.
        assert_eq!(
            titles(index.in_file(Path::new("/p/shop.go"))),
            [
                "limit",
                "Store",
                "Store.Get",
                "Store.List",
                "routes",
                "GET /shop",
                "last"
            ]
        );
        // A class is listed once, where it's first used.
        assert_eq!(titles(index.in_file(Path::new("/p/shop.css"))), ["b", "a"]);
        assert!(index.in_file(Path::new("/p/none.go")).is_empty());
        let mut all = titles(index.in_project(Path::new("/p")));
        all.sort();
        assert_eq!(
            all,
            [
                "GET /shop",
                "Store",
                "Store.Get",
                "Store.List",
                "a",
                "b",
                "last",
                "limit",
                "routes"
            ]
        );
    }

    #[test]
    fn rescan_notices_changes_and_deletes_and_caches() {
        let dir = std::env::temp_dir().join(format!("acky-index-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("node_modules")).unwrap();
        fs::write(dir.join("site.css"), ".btn {}").unwrap();
        fs::write(dir.join("node_modules/x.css"), ".vendor {}").unwrap();
        fs::write(dir.join("card.gohtml"), "{{define \"card\"}}{{end}}").unwrap();
        let mut stamps = HashMap::new();
        let first = rescan(&dir, &mut stamps);
        assert_eq!(first.files.len(), 2, "node_modules skipped");
        assert!(
            rescan(&dir, &mut stamps).files.is_empty(),
            "nothing changed"
        );
        fs::remove_file(dir.join("card.gohtml")).unwrap();
        let gone = rescan(&dir, &mut stamps);
        assert_eq!(gone.removed, [dir.join("card.gohtml")]);
        // The cache round-trips.
        let mut known = Known::new();
        known.insert(
            dir.join("site.css"),
            scan_text(&dir.join("site.css"), ".btn {}"),
        );
        save_cache(&dir, &stamps, &known);
        let (stamps2, known2) = load_cache(&dir);
        assert_eq!(stamps2, stamps);
        assert_eq!(known2[&dir.join("site.css")][0].name, "btn");
        let _ = fs::remove_dir_all(&dir);
    }
}
