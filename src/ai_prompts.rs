//! Your own AI prompts (#29): each one an item in the editor's
//! right-click AI menu, saying what code it is sent and what happens to
//! the answer. Kept only in your global settings.

use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;

use crate::editor::buffer::Buffer;
use crate::highlight::Lang;

/// What a prompt works on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WorksOn {
    /// The function right-clicked in.
    #[default]
    Function,
    /// The selection.
    Selection,
    /// The whole file.
    File,
}

impl WorksOn {
    pub const ALL: [Self; 3] = [Self::Function, Self::Selection, Self::File];

    /// As Settings shows it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Function => "Function at the click",
            Self::Selection => "Selection",
            Self::File => "Whole file",
        }
    }
}

/// What happens to the answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reply {
    /// Shown in the AI panel.
    #[default]
    Panel,
    /// Put in place of the code it was sent.
    Replace,
    /// Put on the lines after the code it was sent.
    Insert,
    /// Put on the clipboard.
    Copy,
    /// AI Comments' own rule: only comment lines are added. Built-in only.
    Comments,
}

impl Reply {
    /// The choices Settings offers every prompt.
    pub const CHOICES: [Self; 4] = [Self::Panel, Self::Replace, Self::Insert, Self::Copy];
}

/// A word from settings.toml; one we don't know is the default, so a
/// typo never stops the file loading.
fn lenient<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + for<'a> Deserialize<'a>,
{
    let value = toml::Value::deserialize(d)?;
    Ok(value.try_into().unwrap_or_default())
}

macro_rules! words {
    ($t:ty { $($word:literal => $v:ident),* }) => {
        impl<'de> Deserialize<'de> for $t {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let word = String::deserialize(d)?;
                Ok(match word.as_str() {
                    $($word => Self::$v,)*
                    _ => Self::default(),
                })
            }
        }
    };
}
words!(WorksOn { "function" => Function, "selection" => Selection, "file" => File });
words!(Reply { "panel" => Panel, "replace" => Replace, "insert" => Insert, "copy" => Copy, "comments" => Comments });

/// One prompt: an item in Right-click › AI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prompt {
    pub title: String,
    /// Shown on hover in the menu.
    pub description: String,
    pub prompt: String,
    #[serde(deserialize_with = "lenient")]
    pub works_on: WorksOn,
    /// Lines sent from before it, when ticked.
    pub before: Option<u32>,
    /// Lines sent from after it, when ticked.
    pub after: Option<u32>,
    /// The file's package and imports.
    pub imports: bool,
    /// The whole file, in place of the lines before and after.
    pub whole_file: bool,
    #[serde(deserialize_with = "lenient")]
    pub answer: Reply,
    /// AI Comments, which Reset puts back.
    pub builtin: bool,
    /// The AI profile it runs on, by id; empty for AI Prompts' default.
    pub profile: String,
}

impl Default for Prompt {
    fn default() -> Self {
        Self {
            title: "New Prompt".into(),
            description: String::new(),
            prompt: String::new(),
            works_on: WorksOn::Function,
            before: None,
            after: None,
            imports: false,
            whole_file: false,
            answer: Reply::Panel,
            builtin: false,
            profile: String::new(),
        }
    }
}

impl Prompt {
    /// What is really done with the answer: only the built-in prompt may
    /// keep to comments.
    pub fn reply(&self) -> Reply {
        match self.answer {
            Reply::Comments if !self.builtin => Reply::Panel,
            r => r,
        }
    }
}

/// The built-in prompt.
pub fn ai_comments() -> Prompt {
    Prompt {
        title: "AI Comments".into(),
        description: "Comments the function, changing no code".into(),
        prompt: crate::editor::ai_comments::SYSTEM_PROMPT.into(),
        answer: Reply::Comments,
        builtin: true,
        ..Prompt::default()
    }
}

/// The prompts a new settings file starts with.
pub fn starters() -> Vec<Prompt> {
    vec![ai_comments()]
}

/// `[ai]` in settings.toml.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ai {
    /// The AI profile prompts use unless they choose their own, by id.
    pub profile: String,
    pub prompts: Vec<Prompt>,
}

impl Default for Ai {
    fn default() -> Self {
        Self {
            profile: String::new(),
            prompts: starters(),
        }
    }
}

impl Ai {
    /// `[ai]` from settings.toml: a prompt that can't be read is left out
    /// and named in `problems`.
    pub fn from_toml(value: toml::Value, problems: &mut Vec<String>) -> Self {
        let toml::Value::Table(mut table) = value else {
            problems.push("ai should be a table".to_owned());
            return Self::default();
        };
        let profile = match table.remove("profile") {
            Some(toml::Value::String(id)) => id,
            Some(_) => {
                problems.push("ai.profile should be a profile's id".to_owned());
                String::new()
            }
            None => String::new(),
        };
        let Some(prompts) = table.remove("prompts") else {
            return Self {
                profile,
                ..Self::default()
            };
        };
        let toml::Value::Array(prompts) = prompts else {
            problems.push("ai.prompts should be a list of [[ai.prompts]]".to_owned());
            return Self::default();
        };
        let prompts = prompts
            .into_iter()
            .enumerate()
            .filter_map(|(i, p)| match p.try_into::<Prompt>() {
                Ok(p) => Some(p),
                Err(e) => {
                    let why = e.to_string();
                    let why = why.lines().next().unwrap_or_default().to_owned();
                    problems.push(format!("ai.prompts number {} was left out: {why}", i + 1));
                    None
                }
            })
            .collect();
        Self { profile, prompts }
    }
}

/// The largest file a prompt sends whole.
const MAX_FILE: usize = 200 * 1024;

/// What a prompt sends, and what it works on.
#[derive(Clone, Debug)]
pub struct Sent {
    /// The code it works on (chars): what Replace swaps and Insert goes
    /// after.
    pub range: std::ops::Range<usize>,
    /// The text of `range` when it was sent.
    pub code: String,
    /// The user message, sent as JSON.
    pub user: serde_json::Value,
    pub system: String,
    /// Everything sent, as one text, that the summary's size is counted from.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "tests check the summary against it")
    )]
    pub all_text: String,
    /// "add.go › func Add(…) · 3 lines + 4 around · about 120 characters"
    pub summary: String,
    /// What it works on, for Activity and the AI panel: "func Add(…)".
    pub name: String,
    /// The buffer's version when it was sent: unchanged, `range` still
    /// holds the code it was sent.
    pub version: u64,
}

/// What `p` sends when run on `target` (the function, the selection or the
/// whole file) in `buf`. `path` is the file, from the project's folder.
pub fn gather(
    p: &Prompt,
    buf: &Buffer,
    lang: Lang,
    path: &str,
    target: std::ops::Range<usize>,
) -> Result<Sent, String> {
    if lang == Lang::Env || (!path.is_empty() && crate::suggestions::never_send(Path::new(path))) {
        return Err("Never sent: this file holds secrets".into());
    }
    let whole = p.works_on == WorksOn::File || p.whole_file;
    if whole && buf.rope().len_bytes() > MAX_FILE {
        return Err("The file is over 200 KB, too big to send".into());
    }
    let file = Path::new(path)
        .file_name()
        .map_or_else(String::new, |f| f.to_string_lossy().into_owned());
    let language = format!("{lang:?}").to_lowercase();
    let first = buf.line_of(target.start);
    let name = match p.works_on {
        WorksOn::File => "whole file".to_owned(),
        WorksOn::Selection => "selection".to_owned(),
        WorksOn::Function => buf
            .line_text(first)
            .trim()
            .trim_end_matches(['{', ':'])
            .trim_end()
            .chars()
            .take(40)
            .collect(),
    };

    if p.reply() == Reply::Comments {
        let prefix = crate::editor::ai_comments::comment_prefix(lang)
            .ok_or("AI Comments doesn't work in this language")?;
        let range = crate::editor::ai_comments::with_comment_above(buf, target, prefix);
        let code = buf.slice(range.clone());
        let user = json!({
            "language": language,
            "path": path,
            "comment_prefix": prefix,
            "function": code,
        });
        let summary = summary(&file, &name, &code, 0, 0, &code);
        return Ok(Sent {
            range,
            all_text: code.clone(),
            code,
            user,
            system: p.prompt.clone(),
            summary,
            name,
            version: buf.version(),
        });
    }

    let code = buf.slice(target.clone());
    let mut user = json!({"language": language, "path": path, "code": code});
    let mut all_text = code.clone();
    let mut around = 0;
    let mut imports = 0;
    if whole && p.works_on != WorksOn::File {
        let text = buf.rope().to_string();
        add_part(&mut all_text, &text);
        user["file"] = text.into();
    } else if !whole {
        if let Some(n) = p.before {
            let from = first.saturating_sub(n as usize);
            let text = buf.slice(buf.line_start(from)..buf.line_start(first));
            around += first - from;
            add_part(&mut all_text, &text);
            user["before"] = text.into();
        }
        if let Some(n) = p.after {
            let last = buf.line_of(target.end);
            let lines = buf.len_lines();
            let from = (last + 1).min(lines);
            let to = (from + n as usize).min(lines);
            let end = if to >= lines {
                buf.len_chars()
            } else {
                buf.line_start(to)
            };
            let text = buf.slice(buf.line_start(from).min(end)..end);
            around += to - from;
            add_part(&mut all_text, &text);
            user["after"] = text.into();
        }
    }
    if p.imports && p.works_on != WorksOn::File && !p.whole_file {
        let head = crate::editor::inline::header(buf.rope(), first, &format!("{lang:?}"));
        if !head.is_empty() {
            imports = head
                .lines()
                .map(str::trim)
                .filter(|l| {
                    !l.is_empty() && !l.starts_with("package ") && *l != "import (" && *l != ")"
                })
                .count();
            add_part(&mut all_text, &head);
            user["imports"] = head.into();
        }
    }
    let summary = summary(&file, &name, &code, around, imports, &all_text);
    Ok(Sent {
        range: target,
        code,
        user,
        system: system_for(p),
        all_text,
        summary,
        name,
        version: buf.version(),
    })
}

/// Add `part` to everything sent, on lines of its own.
fn add_part(all: &mut String, part: &str) {
    if !all.is_empty() && !all.ends_with('\n') {
        all.push('\n');
    }
    all.push_str(part);
}

fn summary(file: &str, name: &str, code: &str, around: usize, imports: usize, all: &str) -> String {
    let lines = code.lines().count().max(1);
    let mut out = format!(
        "{file} › {name} · {lines} line{}",
        if lines == 1 { "" } else { "s" }
    );
    if around > 0 {
        out.push_str(&format!(" + {around} around"));
    }
    if imports > 0 {
        out.push_str(&format!(
            " + {imports} import{}",
            if imports == 1 { "" } else { "s" }
        ));
    }
    out.push_str(&format!(
        " · about {} characters",
        thousands(all.chars().count())
    ));
    out
}

fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// What the model is told: your prompt, then how the message is laid out.
pub fn system_for(p: &Prompt) -> String {
    if p.reply() == Reply::Comments {
        return p.prompt.clone();
    }
    let mut out = format!(
        "{}\n\nThe user message is JSON: language, path, and code (what to work on), with before, after, imports or file when they are sent.",
        p.prompt.trim()
    );
    if matches!(p.reply(), Reply::Replace | Reply::Insert) {
        out.push_str(" Return only code, with no explanation and no markdown fences.");
    }
    out
}

/// An answer without the markdown fences round it.
pub fn strip_fences(answer: &str) -> String {
    let trimmed = answer.trim_end();
    if !trimmed.trim_start().starts_with("```") {
        return answer.to_owned();
    }
    let mut lines: Vec<&str> = trimmed.lines().collect();
    lines.remove(0);
    if lines.last().is_some_and(|l| l.trim() == "```") {
        lines.pop();
    }
    lines.join("\n")
}

/// What an answer did to the code, in lines: "+3 lines -1 line", "+1
/// line", "no lines changed". Said in Activity after every prompt that
/// edits the file.
pub fn line_change(old: &str, new: &str) -> String {
    let diff = similar::TextDiff::from_lines(old, new);
    let (mut added, mut removed) = (0, 0);
    for change in diff.iter_all_changes() {
        match change.tag() {
            similar::ChangeTag::Insert => added += 1,
            similar::ChangeTag::Delete => removed += 1,
            similar::ChangeTag::Equal => {}
        }
    }
    let lines = |n: usize| if n == 1 { "line" } else { "lines" };
    match (added, removed) {
        (0, 0) => "no lines changed".to_owned(),
        (a, 0) => format!("+{a} {}", lines(a)),
        (0, r) => format!("-{r} {}", lines(r)),
        (a, r) => format!("+{a} {} -{r} {}", lines(a), lines(r)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_counted_in_lines() {
        let old = "a\nb\nc\n";
        assert_eq!(line_change(old, "a\nx\nb\nc\n"), "+1 line");
        assert_eq!(line_change(old, "a\nx\ny\nz\nc\n"), "+3 lines -1 line");
        assert_eq!(line_change(old, "a\n"), "-2 lines");
        assert_eq!(line_change(old, old), "no lines changed");
    }
    use crate::settings::Settings;

    fn explain() -> Prompt {
        Prompt {
            title: "Explain".into(),
            description: "Says what it does".into(),
            prompt: "Explain this code.".into(),
            works_on: WorksOn::Selection,
            before: Some(20),
            after: None,
            imports: true,
            whole_file: false,
            answer: Reply::Panel,
            builtin: false,
            profile: String::new(),
        }
    }

    #[test]
    fn fresh_settings_have_ai_comments() {
        assert_eq!(Settings::default().ai.prompts, vec![ai_comments()]);
        assert_eq!(ai_comments().answer, Reply::Comments);
        assert!(ai_comments().builtin);
    }

    #[test]
    fn a_wrongly_typed_prompt_never_resets_settings() {
        let text = "[editor]\nline_height = 1.7\n\n[[ai.prompts]]\ntitle = \"Good\"\n\n[[ai.prompts]]\ntitle = 3\nbefore = \"20\"\n";
        let s = Settings::from_toml(text).unwrap();
        assert_eq!(s.editor.line_height, 1.7);
        assert_eq!(s.ai.prompts.len(), 1);
        assert_eq!(s.ai.prompts[0].title, "Good");
        assert!(
            s.problems.iter().any(|p| p.contains("ai.prompts")),
            "{:?}",
            s.problems
        );
    }

    #[test]
    fn prompts_round_trip_through_toml() {
        let mut s = Settings::default();
        s.ai.prompts.push(explain());
        let text = toml::to_string(&s).unwrap();
        assert!(text.contains("[[ai.prompts]]"), "{text}");
        assert!(text.contains("works_on = \"selection\""), "{text}");
        let back = Settings::from_toml(&text).unwrap();
        assert_eq!(back.ai.prompts, s.ai.prompts);
    }

    #[test]
    fn unknown_values_in_a_prompt_fall_back() {
        let text = "[editor]\nline_height = 1.7\n\n[[ai.prompts]]\ntitle = \"X\"\nworks_on = \"nope\"\nanswer = \"bogus\"\n";
        let s = Settings::from_toml(text).unwrap();
        assert_eq!(s.editor.line_height, 1.7);
        assert_eq!(s.ai.prompts.len(), 1);
        let p = &s.ai.prompts[0];
        assert_eq!(p.title, "X");
        assert_eq!(p.works_on, WorksOn::Function);
        assert_eq!(p.answer, Reply::Panel);
    }

    const GO: &str = "package main\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\nfunc Add(a, b int) int {\n\treturn a + b\n}\n\nfunc Sub(a, b int) int {\n\treturn a - b\n}\n";

    /// `Add`, from its first line to its `}`.
    fn add(buf: &Buffer) -> std::ops::Range<usize> {
        buf.line_start(7)..buf.line_end(9)
    }

    fn panel(works_on: WorksOn) -> Prompt {
        Prompt {
            title: "Explain".into(),
            prompt: "Explain this code.".into(),
            works_on,
            ..Prompt::default()
        }
    }

    #[test]
    fn function_with_lines_around_and_imports() {
        let buf = Buffer::from_str(GO);
        let p = Prompt {
            before: Some(2),
            after: Some(2),
            imports: true,
            ..panel(WorksOn::Function)
        };
        let sent = gather(&p, &buf, Lang::Go, "add.go", add(&buf)).unwrap();
        assert_eq!(
            sent.user["code"],
            "func Add(a, b int) int {\n\treturn a + b\n}"
        );
        assert_eq!(sent.user["before"], ")\n\n");
        assert_eq!(sent.user["after"], "\nfunc Sub(a, b int) int {\n");
        assert!(sent.user["imports"].as_str().unwrap().contains("import ("));
        assert_eq!(sent.user["language"], "go");
        assert_eq!(sent.user["path"], "add.go");
        assert!(sent.user.get("file").is_none());
        assert_eq!(sent.range, add(&buf));
        assert!(sent.system.starts_with("Explain this code."));
    }

    #[test]
    fn whole_file_replaces_before_and_after() {
        let buf = Buffer::from_str(GO);
        let p = Prompt {
            before: Some(5),
            whole_file: true,
            ..panel(WorksOn::Function)
        };
        let sent = gather(&p, &buf, Lang::Go, "add.go", add(&buf)).unwrap();
        assert_eq!(sent.user["file"], GO);
        assert!(sent.user.get("before").is_none());
        assert!(sent.user.get("after").is_none());
    }

    #[test]
    fn a_file_over_200_kb_is_refused() {
        let big = "// x\n".repeat(201 * 1024 / 5 + 1);
        let buf = Buffer::from_str(&big);
        let p = panel(WorksOn::File);
        let all = 0..buf.len_chars();
        assert_eq!(
            gather(&p, &buf, Lang::Go, "big.go", all).unwrap_err(),
            "The file is over 200 KB, too big to send"
        );
    }

    #[test]
    fn secret_files_are_never_sent() {
        let buf = Buffer::from_str("KEY=1\n");
        let p = panel(WorksOn::File);
        assert!(gather(&p, &buf, Lang::Env, ".env", 0..6).is_err());
    }

    #[test]
    fn python_imports_are_sent() {
        let rope = ropey::Rope::from_str("import os\nfrom x import y\n\ndef f():\n    pass\n");
        let head = crate::editor::inline::header(&rope, 3, "Python");
        assert_eq!(head, "import os\nfrom x import y\n");
    }

    #[test]
    fn summary_names_what_was_sent() {
        let buf = Buffer::from_str(GO);
        let p = Prompt {
            before: Some(2),
            after: Some(2),
            imports: true,
            ..panel(WorksOn::Function)
        };
        let sent = gather(&p, &buf, Lang::Go, "src/add.go", add(&buf)).unwrap();
        let chars = sent.all_text.chars().count();
        assert_eq!(
            sent.summary,
            format!(
                "add.go › func Add(a, b int) int · 3 lines + 4 around + 2 imports · about {chars} characters"
            )
        );
        let whole = gather(
            &panel(WorksOn::File),
            &buf,
            Lang::Go,
            "add.go",
            0..buf.len_chars(),
        )
        .unwrap();
        assert!(
            whole.summary.starts_with("add.go › whole file · 14 lines"),
            "{}",
            whole.summary
        );
    }

    #[test]
    fn ai_comments_sends_what_it_always_has() {
        let buf = Buffer::from_str(GO);
        let sent = gather(&ai_comments(), &buf, Lang::Go, "add.go", add(&buf)).unwrap();
        assert_eq!(sent.user["comment_prefix"], "//");
        assert_eq!(
            sent.user["function"],
            "func Add(a, b int) int {\n\treturn a + b\n}"
        );
        assert_eq!(sent.system, crate::editor::ai_comments::SYSTEM_PROMPT);
    }

    #[test]
    fn a_secret_on_any_line_sent_is_hidden_from_the_model() {
        let sh = "export API_TOKEN=ghp_secret\n\ndeploy() {\n  echo hi\n}\n";
        let buf = Buffer::from_str(sh);
        let p = Prompt {
            before: Some(2),
            ..panel(WorksOn::Function)
        };
        let target = buf.line_start(2)..buf.line_end(4);
        let hidden = |mut user: serde_json::Value| {
            crate::mcp::secrets::Hidden::default().hide_json(&mut user);
            user.to_string()
        };
        let sent = gather(&p, &buf, Lang::Shell, "deploy.sh", target).unwrap();
        assert!(sent.user["before"].to_string().contains("ghp_secret"));
        let user = hidden(sent.user);
        assert!(!user.contains("ghp_secret"), "{user}");
        // The whole file after a function: its first line too.
        let p = Prompt {
            whole_file: true,
            ..panel(WorksOn::Function)
        };
        let target = buf.line_start(2)..buf.line_end(4);
        let sent = gather(&p, &buf, Lang::Shell, "deploy.sh", target).unwrap();
        assert!(sent.user["file"].to_string().contains("ghp_secret"));
        let user = hidden(sent.user);
        assert!(!user.contains("ghp_secret"), "{user}");
    }

    #[test]
    fn fenced_answers_lose_their_fences() {
        assert_eq!(strip_fences("```go\nx := 1\n```"), "x := 1");
        assert_eq!(strip_fences("```\nx := 1\n```\n"), "x := 1");
        assert_eq!(strip_fences("x := 1\n"), "x := 1\n");
    }
}
