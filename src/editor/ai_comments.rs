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

/// The commented function to put in place of `original`, or why not: every
/// original line must come back unchanged and in order, and every new line
/// must be a comment.
pub fn check(original: &str, answer: &str, prefix: &str) -> Result<String, String> {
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
    let mut want = original.lines().peekable();
    let mut added = 0;
    for line in &lines {
        if want.peek() == Some(line) {
            want.next();
        } else if line.trim_start().starts_with(prefix) {
            added += 1;
        } else {
            return Err("The model changed the code, so nothing was changed".into());
        }
    }
    if want.next().is_some() {
        return Err("The model left out part of the function, so nothing was changed".into());
    }
    if added == 0 {
        return Err("The model added no comments".into());
    }
    Ok(lines.join("\n"))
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
            "func Add(a, b int) int {\n\treturn a + b // sum\n}",
            "func Add(a, b int) int {\n\treturn a + b\n\tpanic(1)\n}",
            "func Add(a, b int) int {\n}",
            "",
        ] {
            assert!(check(FUNC, answer, "//").is_err(), "{answer:?}");
        }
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
