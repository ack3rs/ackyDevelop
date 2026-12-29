//! AI Comments: ask the Code Suggestions model to comment a function, and
//! take only an answer that adds whole comment lines and leaves every line
//! of code exactly as it was.

use std::ops::Range;

use super::buffer::Buffer;
use crate::highlight::Lang;

/// What the model is told.
pub const SYSTEM_PROMPT: &str = "You add comments to one function. The user message is JSON \
with the file's language, its path and the function's code. Return the same function with \
comments added: one comment directly above the signature saying what the function does (keep \
an existing one there, and don't add a second), and short comments above the parts of the \
body that aren't obvious. Use the language's line comments (comment_prefix), each on a line of \
its own, indented like the code below it. Never change, remove, reorder or re-indent any \
existing line, don't add blank lines, and never put a comment at the end of a line of code. Return only the code, \
with no explanation and no markdown fences.";

/// Line comments for languages AI Comments works in.
pub fn comment_prefix(lang: Lang) -> Option<&'static str> {
    match lang {
        Lang::Go | Lang::JavaScript => Some("//"),
        Lang::Python | Lang::Shell => Some("#"),
        _ => None,
    }
}

/// `function` (chars) from the start of its first line, taking in the
/// comment lines right above it.
pub fn with_comment_above(buf: &Buffer, function: Range<usize>, prefix: &str) -> Range<usize> {
    let mut line = buf.line_of(function.start);
    while line > 0 && buf.line_text(line - 1).trim_start().starts_with(prefix) {
        line -= 1;
    }
    buf.line_start(line)..function.end
}

/// The commented function to put in place of `original`, or why not.
/// Every line of code must come back, in order; a new line may only be a
/// comment. Small models often re-indent, leave trailing spaces, add blank
/// lines or put a comment at the end of a line, so lines are compared
/// without their surrounding whitespace, blank lines are dropped, and an
/// end-of-line comment moves above its line. What goes back is always
/// your own lines, with each comment indented like the code below it.
pub fn check(original: &str, answer: &str, prefix: &str) -> Result<String, String> {
    const KEPT: &str = "Your code is as it was";
    let mut lines: Vec<&str> = answer.trim_end().lines().collect();
    if lines
        .first()
        .is_some_and(|l| l.trim_start().starts_with("```"))
    {
        lines.remove(0);
        if lines.last().is_some_and(|l| l.trim() == "```") {
            lines.pop();
        }
    }
    let indent = |line: &str| line[..line.len() - line.trim_start().len()].to_owned();
    let mut want = original.lines().peekable();
    let mut out: Vec<String> = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    let mut added = 0;
    let keep = |out: &mut Vec<String>, pending: &mut Vec<String>, mine: &str| {
        let at = indent(mine);
        out.extend(pending.drain(..).map(|c| format!("{at}{c}")));
        out.push(mine.to_owned());
    };
    for line in &lines {
        let got = line.trim();
        // A blank line of yours the model dropped comes back.
        while !got.is_empty() && want.peek().is_some_and(|w| w.trim().is_empty()) {
            let blank = want.next().unwrap_or_default();
            out.push(blank.to_owned());
        }
        let mine = want.peek().map(|w| w.trim());
        if mine == Some(got) {
            let w = want.next().unwrap_or_default();
            keep(&mut out, &mut pending, w);
        } else if got.is_empty() {
            // A blank line the model added.
        } else if got.starts_with(prefix) {
            pending.push(got.to_owned());
            added += 1;
        } else if let Some(m) = mine.filter(|m| !m.is_empty())
            && let Some(rest) = got.strip_prefix(m)
            && rest.trim_start().starts_with(prefix)
        {
            // `code // comment`: the comment goes above the code.
            pending.push(rest.trim().to_owned());
            added += 1;
            let w = want.next().unwrap_or_default();
            keep(&mut out, &mut pending, w);
        } else if want.clone().any(|w| w.trim() == got) {
            // It skipped ahead to a later line of yours.
            return Err(format!(
                "Not applied: the model left out part of the function. {KEPT}"
            ));
        } else {
            let shown: String = got.chars().take(60).collect();
            let more = if got.chars().count() > 60 { "…" } else { "" };
            return Err(format!(
                "Not applied: the model rewrote a line of code ({shown}{more}) instead of only adding comments. {KEPT}"
            ));
        }
    }
    if want.any(|w| !w.trim().is_empty()) {
        return Err(format!(
            "Not applied: the model left out part of the function. {KEPT}"
        ));
    }
    if added == 0 {
        return Err("The model added no comments".into());
    }
    let last = out.last().map(|l| indent(l)).unwrap_or_default();
    out.extend(pending.drain(..).map(|c| format!("{last}{c}")));
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FUNC: &str = "func Add(a, b int) int {\n\treturn a + b\n}";

    #[test]
    fn an_answer_that_only_adds_comment_lines_is_taken() {
        let answer = "// Add returns the sum of a and b.\nfunc Add(a, b int) int {\n\t// Plain addition.\n\treturn a + b\n}\n";
        assert_eq!(
            check(FUNC, answer, "//").unwrap(),
            "// Add returns the sum of a and b.\nfunc Add(a, b int) int {\n\t// Plain addition.\n\treturn a + b\n}"
        );
    }

    #[test]
    fn markdown_fences_around_the_answer_are_dropped() {
        let answer = "```go\n// Add adds.\nfunc Add(a, b int) int {\n\treturn a + b\n}\n```";
        assert_eq!(
            check(FUNC, answer, "//").unwrap(),
            "// Add adds.\nfunc Add(a, b int) int {\n\treturn a + b\n}"
        );
    }

    #[test]
    fn an_answer_that_changes_code_is_refused() {
        for answer in [
            "func Add(a, b int) int {\n\treturn b + a\n}",
            "func Add(a, b int) int {\n\treturn a + b\n\tpanic(1)\n}",
            "func Add(a, b int) int {\n}",
            "",
        ] {
            assert!(check(FUNC, answer, "//").is_err(), "{answer:?}");
        }
    }

    #[test]
    fn re_indented_code_is_taken_and_your_lines_kept() {
        // Spaces for tabs, as small models often do: the code is yours.
        let answer = "// Add.\nfunc Add(a, b int) int {\n    // Plain.\n    return a + b\n}";
        assert_eq!(
            check(FUNC, answer, "//").unwrap(),
            "// Add.\nfunc Add(a, b int) int {\n\t// Plain.\n\treturn a + b\n}",
            "each comment is indented like the code below it"
        );
    }

    #[test]
    fn trailing_spaces_and_blank_lines_are_dropped() {
        let answer = "func Add(a, b int) int {  \n\n\t// Sum.\n\treturn a + b\n}\n";
        assert_eq!(
            check(FUNC, answer, "//").unwrap(),
            "func Add(a, b int) int {\n\t// Sum.\n\treturn a + b\n}"
        );
    }

    #[test]
    fn a_comment_at_the_end_of_a_line_moves_above_it() {
        let answer = "func Add(a, b int) int {\n\treturn a + b // sum\n}";
        assert_eq!(
            check(FUNC, answer, "//").unwrap(),
            "func Add(a, b int) int {\n\t// sum\n\treturn a + b\n}"
        );
    }

    #[test]
    fn a_refusal_says_which_line_and_that_your_code_is_untouched() {
        let answer = "// Add.\nfunc Add(a, b int) int {\n\treturn b + a\n}";
        assert_eq!(
            check(FUNC, answer, "//").unwrap_err(),
            "Not applied: the model rewrote a line of code (return b + a) instead of only adding comments. Your code is as it was"
        );
        assert_eq!(
            check(FUNC, "// Add.\nfunc Add(a, b int) int {\n}", "//").unwrap_err(),
            "Not applied: the model left out part of the function. Your code is as it was"
        );
    }

    #[test]
    fn an_answer_with_nothing_new_is_reported() {
        assert_eq!(
            check(FUNC, FUNC, "//").unwrap_err(),
            "The model added no comments"
        );
    }

    #[test]
    fn python_and_shell_use_hash_comments() {
        assert_eq!(comment_prefix(crate::highlight::Lang::Python), Some("#"));
        assert_eq!(comment_prefix(crate::highlight::Lang::Shell), Some("#"));
        assert_eq!(comment_prefix(crate::highlight::Lang::Go), Some("//"));
        assert_eq!(comment_prefix(crate::highlight::Lang::Plain), None);
        let answer = "# Says hi.\ndef hi(n):\n    return n";
        assert!(check("def hi(n):\n    return n", answer, "#").is_ok());
    }

    #[test]
    fn the_comment_above_a_function_goes_with_it() {
        let text = "package main\n\n// Add adds.\n// Really.\nfunc Add() {}\n";
        let buf = crate::editor::buffer::Buffer::from_str(text);
        let start = text.find("func").unwrap();
        let range = with_comment_above(&buf, start..start + 13, "//");
        assert_eq!(&text[range], "// Add adds.\n// Really.\nfunc Add() {}");
    }
}
