//! What each MCP tool does in the open project (#34). Reading is done at
//! once, on a thread if it could be slow. Anything that changes something
//! becomes a question first, and is worked out again after the answer: the
//! file may have changed while it waited.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use super::protocol::Answer;
use super::secrets::{self, HIDDEN};
use crate::app::{BottomTool, Workspace};
use crate::commands::{self, Cmd};
use crate::panels::editor::SaveError;
use crate::settings::Settings;

/// What "Always for this session" covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Edit,
    Save,
    Run,
}

/// What the user is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub kind: Kind,
    /// After the client's name: "wants to save a.txt".
    pub title: String,
    /// What exactly, in full. The mark is `+`, `-` or a space.
    pub lines: Vec<(char, String)>,
}

pub enum Step {
    Done(String),
    /// Too slow for a frame.
    Work(Box<dyn FnOnce() -> Answer + Send>),
    Ask(Question),
}

/// What came of doing something the user allowed.
pub enum Done {
    Text(String),
    /// A command started in this terminal tab: wait this long for it.
    Started(u64, Duration),
    /// One of the editor's own, for the app to run.
    Command(Cmd),
}

const MAX_LINES: usize = 2000;
const MAX_MATCHES: usize = 200;
const MAX_LISTED: usize = 5000;
/// How much of a command's output is given, from the end.
const MAX_OUTPUT: usize = 50_000;

/// A free tool's answer, or the question to ask first.
pub fn start(
    ws: &mut Workspace,
    state: &commands::State,
    tool: &str,
    args: &Value,
) -> Result<Step, String> {
    let done = |text| Ok(Step::Done(text));
    match tool {
        "editor_state" => done(editor_state(ws)),
        "list_files" => {
            let root = ws.project.path.clone();
            let part = text(args, "containing").unwrap_or_default().to_lowercase();
            Ok(Step::Work(Box::new(move || Ok(list_files(&root, &part)))))
        }
        "read_file" => {
            let path = existing(ws, needed(args, "path")?)?;
            let content = content(ws, &path)?;
            let first = number(args, "start_line").unwrap_or(1).max(1);
            let count = number(args, "line_count").unwrap_or(MAX_LINES);
            done(read(&shown(ws, &path), &content, first, count))
        }
        "search" => search(ws, args),
        "get_problems" => problems(ws, args).map(Step::Done),
        "get_symbols" => symbols(ws, args).map(Step::Done),
        "open_file" => {
            let path = existing(ws, needed(args, "path")?)?;
            let line = number(args, "line").map(|l| l.saturating_sub(1));
            ws.editor.open_at(&path, line);
            match ws.editor.error.take() {
                Some(e) => Err(e),
                None => done(format!("Showing {}", shown(ws, &path))),
            }
        }
        "list_commands" => {
            let list = commands::COMMANDS.iter().map(|c| {
                let now = commands::available(c.cmd, state);
                let now = now.map_or_else(|why| format!(" (not now: {why})"), |()| String::new());
                format!("{}: {}{now}", c.id, c.title)
            });
            done(list.collect::<Vec<_>>().join("\n"))
        }
        "edit_file" => {
            let edit = Edit::find(ws, args)?;
            let mut lines = marked('-', &edit.old);
            lines.extend(marked('+', &edit.new));
            ask(Kind::Edit, format!("edit {}", shown(ws, &edit.path)), lines)
        }
        "create_file" => {
            let path = fresh(ws, needed(args, "path")?)?;
            let lines = marked('+', needed(args, "content")?);
            ask(Kind::Edit, format!("create {}", shown(ws, &path)), lines)
        }
        "save_file" => {
            let names = unsaved(ws, args)?;
            let names: Vec<String> = names.iter().map(|(_, p)| shown(ws, p)).collect();
            let title = match names.as_slice() {
                [] => {
                    let left = left_unsaved(ws, args);
                    return done(match left.is_empty() {
                        true => "Nothing to save".into(),
                        false => format!("Nothing to save: {} is off limits", left.join(", ")),
                    });
                }
                [one] => format!("save {one}"),
                more => format!("save {} files", more.len()),
            };
            let lines = names.into_iter().map(|n| (' ', n)).collect();
            ask(Kind::Save, title, lines)
        }
        "run_command" => {
            let command = needed(args, "command")?;
            ask(Kind::Run, "run a command".into(), marked(' ', command))
        }
        "run_editor_command" => {
            let command = editor_command(args, state)?;
            let title = format!("use an editor command: {}", command.title);
            ask(Kind::Run, title, vec![(' ', command.id.to_owned())])
        }
        _ => Err("Unknown tool".into()),
    }
}

fn ask(kind: Kind, what: String, lines: Vec<(char, String)>) -> Result<Step, String> {
    Ok(Step::Ask(Question {
        kind,
        title: format!("wants to {}", plain(&what)),
        lines,
    }))
}

/// Do what the user allowed.
pub fn perform(
    ws: &mut Workspace,
    ctx: &egui::Context,
    settings: &Settings,
    state: &commands::State,
    tool: &str,
    args: &Value,
) -> Result<Done, String> {
    match tool {
        "edit_file" => {
            let edit = Edit::find(ws, args)?;
            let i = open_behind(ws, &edit.path)?;
            let doc = &mut ws.editor.docs[i];
            if doc.read_only {
                return Err(format!("{} is read-only", shown(ws, &edit.path)));
            }
            let from = doc.text[..edit.at].chars().count();
            let range = from..from + edit.old.chars().count();
            doc.replace_ranges(&[(range, edit.new)], None);
            let name = shown(ws, &edit.path);
            Ok(Done::Text(format!("Edited {name}. It isn't saved yet")))
        }
        "create_file" => {
            let path = fresh(ws, needed(args, "path")?)?;
            let fail = |e: std::io::Error| format!("Couldn't create it: {e}");
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(fail)?;
            }
            let mut file = std::fs::File::create_new(&path).map_err(fail)?;
            file.write_all(needed(args, "content")?.as_bytes())
                .map_err(fail)?;
            drop(file);
            ws.file_tree.refresh();
            open_behind(ws, &path)?;
            Ok(Done::Text(format!("Created {}", shown(ws, &path))))
        }
        "save_file" => {
            let mut said = Vec::new();
            let mut failed = false;
            for (id, path) in unsaved(ws, args)? {
                let name = shown(ws, &path);
                let Some(doc) = ws.editor.doc_mut(id) else {
                    continue;
                };
                let problem = match doc.save() {
                    Ok(()) => {
                        said.push(format!("Saved {name}"));
                        continue;
                    }
                    Err(SaveError::ChangedOnDisk) => {
                        "it changed on disk. The user has to choose which to keep".into()
                    }
                    Err(SaveError::Io(e)) => e,
                    Err(SaveError::NoPath) => "it has no name yet".into(),
                };
                failed = true;
                said.push(format!("{name} wasn't saved: {problem}"));
            }
            for name in left_unsaved(ws, args) {
                said.push(format!("Left {name} unsaved: it's off limits"));
            }
            let said = match said.is_empty() {
                true => "Nothing to save".into(),
                false => said.join("\n"),
            };
            if failed {
                Err(said)
            } else {
                Ok(Done::Text(said))
            }
        }
        "run_command" => {
            let command = needed(args, "command")?;
            let wait = number(args, "timeout_seconds").unwrap_or(30).clamp(1, 600);
            let short: String = plain(command).chars().take(24).collect();
            let root = ws.project.path.clone();
            let id = ws.terminal.open_session(
                ctx,
                &format!("MCP: {short}"),
                Some(&root),
                Some(command),
                &settings.terminal,
            );
            ws.layout.show_bottom(BottomTool::Terminal);
            Ok(Done::Started(id, Duration::from_secs(wait as u64)))
        }
        "run_editor_command" => Ok(Done::Command(editor_command(args, state)?.cmd)),
        _ => Err("Unknown tool".into()),
    }
}

/// A command's output so far, and how it ended if it has. None once its tab
/// is closed.
pub fn output(ws: &mut Workspace, id: u64) -> Option<(String, Option<String>)> {
    let tab = ws.terminal.tabs.iter_mut().find(|t| t.id == id)?;
    let Some(session) = &mut tab.session else {
        return Some((String::new(), Some(tab.error.clone().unwrap_or_default())));
    };
    let text = secrets::hide(session.all_text().trim_end());
    let extra = text.chars().count().saturating_sub(MAX_OUTPUT);
    let text = match text.char_indices().nth(extra) {
        Some((from, _)) if extra > 0 => format!("[start left out]\n{}", &text[from..]),
        _ => text,
    };
    Some((text, session.exit.clone()))
}

// ---- arguments ----------------------------------------------------------

fn text<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args[name].as_str()
}

fn needed<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    let given =
        text(args, name).filter(|t| name == "new_text" || name == "content" || !t.is_empty());
    given.ok_or_else(|| format!("{name} is needed, as text"))
}

pub fn number(args: &Value, name: &str) -> Option<usize> {
    args[name].as_u64().map(|n| n as usize)
}

fn editor_command(
    args: &Value,
    state: &commands::State,
) -> Result<&'static commands::Command, String> {
    let id = needed(args, "id")?;
    let command = commands::by_id(id).ok_or("No such command: see list_commands")?;
    commands::available(command.cmd, state)?;
    Ok(command)
}

// ---- paths ----------------------------------------------------------------

/// A file in the project whose text may be given out, links followed.
fn existing(ws: &Workspace, given: &str) -> Result<PathBuf, String> {
    let path = ws.project.path.join(given);
    let real = path
        .canonicalize()
        .map_err(|_| format!("There's no such file: {given}"))?;
    if !real.is_file() {
        return Err(format!("{given} isn't a file"));
    }
    let path = inside(ws, &real, given)?;
    allowed(&path, &[".git"])?;
    Ok(path)
}

/// Where a new file may go.
fn fresh(ws: &Workspace, given: &str) -> Result<PathBuf, String> {
    let path = ws.project.path.join(given);
    if path.components().any(|c| c == Component::ParentDir) || given.ends_with('/') {
        return Err("Give a plain path in the project".into());
    }
    if path.symlink_metadata().is_ok() {
        return Err(format!("{given} already exists"));
    }
    // The nearest folder there is decides where it really goes.
    let folder = path.ancestors().skip(1).find_map(|a| {
        let real = a.canonicalize().ok()?;
        Some(real.join(path.strip_prefix(a).ok()?))
    });
    let path = inside(ws, &folder.ok_or("There's no such folder")?, given)?;
    changeable(&path)?;
    Ok(path)
}

/// `real` as the editor names it, if it's in the project.
fn inside(ws: &Workspace, real: &Path, given: &str) -> Result<PathBuf, String> {
    let root = &ws.project.path;
    let real_root = root.canonicalize().map_err(|e| e.to_string())?;
    let rel = real
        .strip_prefix(real_root)
        .map_err(|_| format!("{given} is outside the project"))?;
    Ok(root.join(rel))
}

fn allowed(path: &Path, folders: &[&str]) -> Result<(), String> {
    if crate::suggestions::never_send(path) {
        return Err("ackyDevelop doesn't give this file out: it may hold secrets".into());
    }
    let within = |c: Component| {
        let name = c.as_os_str().to_string_lossy();
        folders.iter().any(|f| name.eq_ignore_ascii_case(f))
    };
    match path.components().any(within) {
        true => Err("That folder is off limits".into()),
        false => Ok(()),
    }
}

/// Git runs what's in `.git`, and `.acky` is the editor's own.
fn changeable(path: &Path) -> Result<(), String> {
    allowed(path, &[".git", ".acky"])
}

/// A path as it's shown: from the project's folder.
fn shown(ws: &Workspace, path: &Path) -> String {
    let path = path.strip_prefix(&ws.project.path).unwrap_or(path);
    path.display().to_string()
}

/// The text of a file: its tab's, if it has one.
fn content(ws: &Workspace, path: &Path) -> Result<String, String> {
    if let Some(doc) = ws.editor.doc_at(path) {
        return Ok(doc.text.clone());
    }
    let size = path.metadata().map_or(0, |m| m.len());
    if size > 10 << 20 {
        return Err("That file is too big".into());
    }
    crate::project_files::read_text(path).ok_or_else(|| "That isn't a text file".into())
}

/// The tab for `path`, opened if need be without leaving the current one.
fn open_behind(ws: &mut Workspace, path: &Path) -> Result<usize, String> {
    let editor = &mut ws.editor;
    let find = |docs: &[crate::panels::editor::Doc]| {
        docs.iter().position(|d| d.path.as_deref() == Some(path))
    };
    if find(&editor.docs).is_none() {
        let (active, any) = (editor.active, !editor.docs.is_empty());
        editor.open(path);
        if any {
            editor.active = active;
        }
    }
    find(&editor.docs).ok_or_else(|| editor.error.take().unwrap_or_default())
}

// ---- changing -------------------------------------------------------------

struct Edit {
    path: PathBuf,
    /// Where in the text, in bytes.
    at: usize,
    old: String,
    new: String,
}

impl Edit {
    fn find(ws: &Workspace, args: &Value) -> Result<Self, String> {
        let path = existing(ws, needed(args, "path")?)?;
        changeable(&path)?;
        let old = needed(args, "old_text")?;
        let new = needed(args, "new_text")?;
        let content = content(ws, &path)?;
        // Hidden lines don't count, and saying so would let a client guess
        // at what they hold.
        let hidden = hidden_lines(&content);
        let seen = |at: usize| {
            let first = content[..at].matches('\n').count();
            let last = first + old.trim_end_matches('\n').matches('\n').count();
            !hidden[first..=last.min(hidden.len() - 1)].contains(&true)
        };
        let found: Vec<usize> = content
            .match_indices(old)
            .map(|(at, _)| at)
            .filter(|at| seen(*at))
            .collect();
        let name = shown(ws, &path);
        match found.as_slice() {
            [at] => Ok(Self {
                path,
                at: *at,
                old: old.to_owned(),
                new: new.to_owned(),
            }),
            [] => Err(format!("That text isn't in {name}. Read it again")),
            more => Err(format!(
                "That text is in {name} in {} places. Give more of what's around it",
                more.len()
            )),
        }
    }
}

/// For each line, whether it's hidden from clients. Never empty.
fn hidden_lines(content: &str) -> Vec<bool> {
    let hidden = secrets::hide(content);
    let lines = hidden.split('\n');
    lines.map(|l| l.trim_end_matches('\r') == HIDDEN).collect()
}

/// Tabs with unsaved edits: the one asked for, or all that have a file.
fn unsaved(ws: &Workspace, args: &Value) -> Result<Vec<(u64, PathBuf)>, String> {
    let only = match text(args, "path") {
        Some(given) => Some(existing(ws, given)?),
        None => None,
    };
    if let Some(path) = &only {
        changeable(path)?;
    }
    let docs = ws.editor.docs.iter().filter(|d| d.is_dirty());
    Ok(docs
        .filter_map(|d| Some((d.id, d.path.clone()?)))
        .filter(|(_, p)| only.as_ref().is_none_or(|o| o == p))
        // Saving everything still never touches what it couldn't name.
        .filter(|(_, p)| changeable(p).is_ok())
        .collect())
}

/// Unsaved tabs `save_file` with no path leaves alone, as shown.
fn left_unsaved(ws: &Workspace, args: &Value) -> Vec<String> {
    if text(args, "path").is_some() {
        return Vec::new();
    }
    ws.editor
        .docs
        .iter()
        .filter(|d| d.is_dirty())
        .filter_map(|d| d.path.as_ref())
        .filter(|p| changeable(p).is_err())
        .map(|p| shown(ws, p))
        .collect()
}

/// Lines to show in a question, with nothing able to disguise itself.
fn marked(mark: char, text: &str) -> Vec<(char, String)> {
    let text = text.strip_suffix('\n').unwrap_or(text);
    text.split('\n').map(|l| (mark, plain(l))).collect()
}

/// `text` with control characters, and invisible ones that could reorder or
/// hide what's around them, written out.
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let unseen = matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
            | '\u{e0000}'..='\u{e0fff}');
        if c == '\t' {
            out.push_str("    ");
        } else if c.is_control() || unseen {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

// ---- reading ----------------------------------------------------------------

fn editor_state(ws: &Workspace) -> String {
    let mut out = format!(
        "Project: {} ({})\n",
        ws.project.name,
        ws.project.path.display()
    );
    if let Some(branch) = ws.git.branch().or_else(|| ws.project.branch.clone()) {
        out += &format!("Branch: {branch}\n");
    }
    out += "Tabs:\n";
    for (i, doc) in ws.editor.docs.iter().enumerate() {
        let name = doc.path.as_deref().map(|p| shown(ws, p));
        let mut notes = Vec::new();
        if doc.is_dirty() {
            notes.push("unsaved");
        }
        if i == ws.editor.active {
            notes.push("active");
        }
        let notes = match notes.is_empty() {
            true => String::new(),
            false => format!(" ({})", notes.join(", ")),
        };
        out += &format!("- {}{notes}\n", name.unwrap_or_else(|| doc.title()));
    }
    let Some(doc) = ws.editor.active_doc() else {
        return out;
    };
    out += &format!("Cursor: line {}, column {}\n", doc.cursor.0, doc.cursor.1);
    let range = doc.selection();
    let secret = doc
        .path
        .as_deref()
        .is_some_and(|p| existing(ws, &p.to_string_lossy()).is_err());
    if range.is_empty() || secret {
        return out;
    }
    let byte = |n: usize| {
        let mut at = doc.text.char_indices().map(|(i, _)| i);
        at.nth(n).unwrap_or(doc.text.len())
    };
    let (from, to) = (byte(range.start), byte(range.end));
    let first = doc.text[..from].matches('\n').count();
    let hidden = hidden_lines(&doc.text);
    // A line is judged whole: the part selected might be just the secret.
    let part = doc.text[from..to].split('\n').enumerate().map(|(i, part)| {
        let hide = hidden.get(first + i).copied().unwrap_or(false);
        if hide { HIDDEN } else { part }
    });
    let part = part.take(MAX_LINES).collect::<Vec<_>>().join("\n");
    out + &format!("Selected, from line {}:\n{part}\n", first + 1)
}

fn list_files(root: &Path, part: &str) -> String {
    let files = crate::project_files::walk(root);
    let mut names: Vec<String> = files
        .iter()
        .filter_map(|(p, _)| Some(p.strip_prefix(root).ok()?.display().to_string()))
        .filter(|n| n.to_lowercase().contains(part))
        .collect();
    names.sort();
    limited(names, MAX_LISTED)
}

/// The first `most` of a list, saying so if there are more.
fn limited(mut list: Vec<String>, most: usize) -> String {
    let more = list.len().saturating_sub(most);
    list.truncate(most);
    if more > 0 {
        list.push(format!("[and {more} more]"));
    }
    match list.is_empty() {
        true => "None".into(),
        false => list.join("\n"),
    }
}

fn read(name: &str, content: &str, first: usize, count: usize) -> String {
    let hidden = secrets::hide(content);
    let lines: Vec<&str> = hidden.split_inclusive('\n').collect();
    let from = (first - 1).min(lines.len());
    let to = (from + count.clamp(1, MAX_LINES)).min(lines.len());
    let part = lines[from..to].concat();
    if part.is_empty() {
        return format!("{name} has {} lines", lines.len());
    }
    format!("{name}, lines {}-{to} of {}\n{part}", from + 1, lines.len())
}

fn search(ws: &Workspace, args: &Value) -> Result<Step, String> {
    let on = |name: &str| args[name].as_bool().unwrap_or(false);
    let query = crate::find::Query {
        text: needed(args, "query")?.to_owned(),
        match_case: on("match_case"),
        whole_word: on("whole_word"),
        regex: on("regex"),
    };
    let matcher = query.compile()?.ok_or("query is needed, as text")?;
    let root = ws.project.path.clone();
    let docs = ws.editor.docs.iter();
    let open: HashMap<PathBuf, String> = docs
        .filter_map(|d| Some((d.path.clone()?, d.text.clone())))
        .collect();
    Ok(Step::Work(Box::new(move || {
        let mut found = Vec::new();
        let mut files: Vec<PathBuf> = crate::project_files::walk(&root)
            .into_iter()
            .map(|(p, _)| p)
            .filter(|p| !crate::suggestions::never_send(p))
            .collect();
        files.sort();
        for path in files {
            let text = open.get(&path).cloned();
            let Some(text) = text.or_else(|| crate::project_files::read_text(&path)) else {
                continue;
            };
            if matcher.find_all(&text).is_empty() {
                continue;
            }
            // Again without the secrets, so a search can't find them out.
            let text = secrets::hide(&text);
            let name = path.strip_prefix(&root).unwrap_or(&path).display();
            let lines: Vec<&str> = text.lines().collect();
            let (mut at, mut line, mut last) = (0, 0, None);
            for hit in matcher.find_all(&text) {
                line += text[at..hit.bytes.start].matches('\n').count();
                at = hit.bytes.start;
                let shown = lines.get(line).copied().unwrap_or_default();
                if last == Some(line) || shown == HIDDEN {
                    continue;
                }
                last = Some(line);
                let short: String = shown.trim().chars().take(300).collect();
                found.push(format!("{name}:{}: {short}", line + 1));
                if found.len() >= MAX_MATCHES {
                    found.push(format!("[stopped at {MAX_MATCHES}: be more specific]"));
                    return Ok(found.join("\n"));
                }
            }
        }
        Ok(match found.is_empty() {
            true => "No matches".into(),
            false => found.join("\n"),
        })
    })))
}

/// The file a list is limited to, if one was given.
fn only(ws: &Workspace, args: &Value) -> Result<Option<PathBuf>, String> {
    text(args, "path").map(|p| existing(ws, p)).transpose()
}

fn problems(ws: &Workspace, args: &Value) -> Result<String, String> {
    use crate::lsp::Severity;
    let only = only(ws, args)?;
    let mut found = Vec::new();
    for (path, list) in ws.all_problems() {
        if only.as_ref().is_some_and(|o| *o != path) || crate::suggestions::never_send(&path) {
            continue;
        }
        for d in list {
            let kind = match d.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
                Severity::Info => "info",
            };
            let (line, said) = (d.start.0 + 1, secrets::hide(&d.message));
            found.push((d.severity, path.clone(), line, format!("{kind}: {said}")));
        }
    }
    found.sort();
    let list = found.into_iter();
    let list = list.map(|(_, p, line, said)| format!("{}:{line}: {said}", shown(ws, &p)));
    Ok(limited(list.collect(), 500))
}

fn symbols(ws: &Workspace, args: &Value) -> Result<String, String> {
    let only = only(ws, args)?;
    let part = text(args, "containing").unwrap_or_default().to_lowercase();
    let index = ws.index.shared.read().map_err(|_| "The index failed")?;
    let found = match &only {
        Some(path) => index.in_file(path),
        None => index.in_project(&ws.project.path),
    };
    let mut found: Vec<_> = found
        .into_iter()
        .filter(|s| s.name.to_lowercase().contains(&part))
        .filter(|s| !crate::suggestions::never_send(&s.path))
        .map(|s| {
            let what = format!("{} {}", s.kind.label(), s.title());
            (shown(ws, &s.path), s.line + 1, what)
        })
        .collect();
    found.sort();
    let list = found
        .into_iter()
        .map(|(p, line, s)| format!("{p}:{line}: {s}"));
    Ok(limited(list.collect(), 1000))
}
