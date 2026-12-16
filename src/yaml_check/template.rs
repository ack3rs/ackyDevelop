//! Go template actions (`{{ … }}`) in YAML (#48, #52).
//!
//! A chart isn't YAML until it's rendered, so it's checked as rendered, as
//! nearly as can be told from the text: an action that outputs something
//! becomes letters, one that doesn't (`if`, `end`, `$x := …`, a comment)
//! disappears, and of an `if … else …` only one branch is kept at a time.
//! Each way of choosing branches is a *variant*, checked on its own.

use std::collections::HashSet;
use std::ops::Range;

/// Never more than this many variants, however many `else if`s there are.
const MAX_VARIANTS: usize = 4;

#[derive(Debug)]
struct Action {
    range: Range<usize>,
    /// Writes something into the file, as far as we know.
    output: bool,
}

#[derive(Debug)]
struct Block {
    /// The text of each branch, between the actions.
    branches: Vec<Range<usize>>,
    /// `define`: a piece of text used somewhere else. Not checked.
    define: bool,
}

/// The actions in a text and the blocks they make.
#[derive(Debug, Default)]
pub struct Template {
    actions: Vec<Action>,
    blocks: Vec<Block>,
}

/// The text being checked. It starts as the file and gets edited (bad
/// lines hidden, tabs replaced) while every char remembers where it came
/// from.
#[derive(Clone, Debug)]
pub struct Work {
    pub ch: Vec<char>,
    /// The char offset in the file.
    pub at: Vec<usize>,
    /// Left out of what the parser reads.
    pub hidden: Vec<bool>,
}

impl Work {
    /// What the parser reads, and where each of its chars is in `ch`. The
    /// lines starting at `deeper` are indented past everything else.
    pub fn visible(&self, deeper: &HashSet<usize>) -> (String, Vec<usize>) {
        let widest = if deeper.is_empty() {
            0
        } else {
            self.ch
                .split(|c| *c == '\n')
                .map(|l| l.iter().take_while(|c| **c == ' ').count())
                .max()
                .unwrap_or(0)
        };
        let mut text = String::with_capacity(self.ch.len());
        let mut from = Vec::with_capacity(self.ch.len());
        for (i, c) in self.ch.iter().enumerate() {
            if deeper.contains(&i) {
                text.extend(std::iter::repeat_n(' ', widest + 1));
                from.extend(std::iter::repeat_n(i, widest + 1));
            }
            if !self.hidden[i] {
                text.push(*c);
                from.push(i);
            }
        }
        (text, from)
    }

    /// A range of `ch` as a range of the file.
    pub fn original(&self, r: Range<usize>) -> Range<usize> {
        let before = |i: usize| i.checked_sub(1).map_or(0, |i| self.at[i] + 1);
        let start = self.at.get(r.start).copied().unwrap_or(before(r.start));
        start..if r.is_empty() {
            start
        } else {
            before(r.end).max(start)
        }
    }

    /// Replace ranges of `ch` (sorted, not overlapping).
    pub fn edit(&mut self, edits: &[(Range<usize>, String)]) {
        for (r, with) in edits.iter().rev() {
            let at = self.original(r.clone()).start;
            let n = with.chars().count();
            self.ch.splice(r.clone(), with.chars());
            self.at.splice(r.clone(), std::iter::repeat_n(at, n));
            self.hidden.splice(r.clone(), std::iter::repeat_n(false, n));
        }
    }
}

impl Template {
    pub fn parse(c: &[char]) -> Self {
        let mut out = Self::default();
        // Open blocks: their finished branches, where the current one
        // starts, and whether it's a define.
        let mut open: Vec<(Vec<Range<usize>>, usize, bool)> = Vec::new();
        let mut i = 0;
        while i + 1 < c.len() {
            if c[i] != '{' || c[i + 1] != '{' {
                i += 1;
                continue;
            }
            let Some(close) =
                (i + 2..c.len().saturating_sub(1)).find(|&j| c[j] == '}' && c[j + 1] == '}')
            else {
                break; // unterminated: let the parser say so
            };
            let end = close + 2;
            let inner: String = c[i + 2..close].iter().collect();
            let inner = inner.trim_start_matches('-').trim_start();
            let word: String = inner.chars().take_while(|c| c.is_alphabetic()).collect();
            // `${{ … }}` is GitHub's or Azure's, which have no blocks.
            let go = i == 0 || c[i - 1] != '$';
            let mut output = false;
            match word.as_str() {
                "if" | "with" | "range" | "block" if go => open.push((Vec::new(), end, false)),
                "define" if go => open.push((Vec::new(), end, true)),
                "else" if go => {
                    if let Some((branches, start, _)) = open.last_mut() {
                        branches.push(*start..i);
                        *start = end;
                    }
                }
                "end" if go => {
                    if let Some((mut branches, start, define)) = open.pop() {
                        branches.push(start..i);
                        out.blocks.push(Block { branches, define });
                    }
                }
                "break" | "continue" if go => {}
                _ => output = !(go && (inner.starts_with("/*") || is_assignment(inner))),
            }
            out.actions.push(Action {
                range: i..end,
                output,
            });
            i = end;
        }
        out
    }

    /// How many ways to choose branches are worth checking.
    pub fn variants(&self) -> usize {
        self.blocks
            .iter()
            .map(|b| b.branches.len())
            .max()
            .unwrap_or(1)
            .clamp(1, MAX_VARIANTS)
    }

    /// The text with branch `variant` (or the last one) of every block.
    pub fn render(&self, c: &[char], variant: usize) -> Work {
        let mut work = Work {
            ch: c.to_vec(),
            at: (0..c.len()).collect(),
            hidden: vec![false; c.len()],
        };
        if self.actions.is_empty() {
            return work;
        }
        let mut action = vec![false; c.len()];
        for a in &self.actions {
            let mut hide = !a.output;
            for i in a.range.clone() {
                action[i] = true;
                // An action over several lines stands on its first one.
                hide |= c[i] == '\n';
                work.hidden[i] = hide;
                work.ch[i] = 'x';
            }
        }
        for b in &self.blocks {
            let keep = variant.min(b.branches.len() - 1);
            for (n, r) in b.branches.iter().enumerate() {
                if n != keep || b.define {
                    for i in r.clone() {
                        action[i] = true;
                        work.hidden[i] = true;
                    }
                }
            }
        }
        // Lines of nothing but actions go, indentation included: an empty
        // line is fine anywhere, even in a block of text.
        let mut line = 0;
        while line < c.len() {
            let end = (line..c.len())
                .find(|&i| c[i] == '\n' && !work.hidden[i])
                .unwrap_or(c.len());
            if (line..end).any(|i| action[i])
                && (line..end).all(|i| action[i] || c[i].is_whitespace())
            {
                work.hidden[line..end].iter_mut().for_each(|h| *h = true);
            }
            line = end + 1;
        }
        for (i, &original) in c.iter().enumerate() {
            if work.hidden[i] {
                work.ch[i] = if original == '\n' { '\n' } else { ' ' };
            }
        }
        work
    }

    /// `work` without the blocks `at` isn't in. None if there are none.
    pub fn without_others(&self, work: &Work, at: usize) -> Option<Work> {
        let others: Vec<&Range<usize>> = self
            .blocks
            .iter()
            .filter(|b| !b.branches.iter().any(|r| r.contains(&at)))
            .flat_map(|b| &b.branches)
            .collect();
        if others.is_empty() {
            return None;
        }
        let mut alone = work.clone();
        for i in 0..alone.ch.len() {
            if others.iter().any(|r| r.contains(&alone.at[i])) {
                alone.hidden[i] = true;
                if alone.ch[i] != '\n' {
                    alone.ch[i] = ' ';
                }
            }
        }
        Some(alone)
    }

    /// Whether an action writes part of `r`.
    pub fn touches(&self, r: &Range<usize>) -> bool {
        self.actions
            .iter()
            .any(|a| a.range.start < r.end && r.start < a.range.end)
    }

    /// Whether the text at `a` and at `b` can end up in the same output:
    /// in the same branch, or one around the other. Two separate `if`s may
    /// exclude each other, so they don't count.
    pub fn together(&self, a: usize, b: usize) -> bool {
        let branch = |block: &Block, at| block.branches.iter().position(|r| r.contains(&at));
        let (mut only_a, mut only_b) = (false, false);
        for block in &self.blocks {
            match (branch(block, a), branch(block, b)) {
                (Some(x), Some(y)) if x != y => return false,
                (Some(_), None) => only_a = true,
                (None, Some(_)) => only_b = true,
                _ => {}
            }
        }
        !(only_a && only_b)
    }
}

/// `$x := …` or `$x = …`.
fn is_assignment(inner: &str) -> bool {
    let Some(rest) = inner.strip_prefix('$') else {
        return false;
    };
    let rest = rest
        .trim_start_matches(|c: char| c.is_alphanumeric() || c == '_')
        .trim_start();
    rest.starts_with(":=") || (rest.starts_with('=') && !rest.starts_with("=="))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(text: &str, variant: usize) -> String {
        let c: Vec<char> = text.chars().collect();
        Template::parse(&c)
            .render(&c, variant)
            .visible(&HashSet::new())
            .0
    }

    #[test]
    fn actions_become_letters_or_disappear() {
        assert_eq!(rendered("a: {{ .x }}\n", 0), "a: xxxxxxxx\n");
        assert_eq!(rendered("a: 1\n  {{- end }}\nc: 1\n", 0), "a: 1\n\nc: 1\n");
        assert_eq!(rendered("{{ $a := 1 }}b: 1\n", 0), "b: 1\n");
        assert_eq!(rendered("{{/* note */}}\n", 0), "\n");
        // Over two lines: it stands on the first.
        assert_eq!(rendered("a: {{ f\n .x }}\nb: 1\n", 0), "a: xxxx\nb: 1\n");
        assert_eq!(rendered("a: 1\n", 0), "a: 1\n");
        assert_eq!(rendered("a: {{ .x\n", 0), "a: {{ .x\n", "unterminated");
        assert_eq!(rendered("a: ${{ if x }}\n", 0), "a: $xxxxxxxxxx\n");
    }

    #[test]
    fn one_branch_is_kept_at_a_time() {
        let t = "{{ if .a }}\na: 1\n{{ else if .b }}\nb: 1\n{{ else }}\nc: 1\n{{ end }}\nd: 1\n";
        let words = |v| rendered(t, v).split_whitespace().collect::<String>();
        assert_eq!(words(0), "a:1d:1");
        assert_eq!(words(1), "b:1d:1");
        assert_eq!(words(2), "c:1d:1");
        let c: Vec<char> = t.chars().collect();
        assert_eq!(Template::parse(&c).variants(), 3);
        // On one line.
        let t = "a: {{ if .x }}b{{ else }}\"c: d\"{{ end }}\n";
        assert_eq!(rendered(t, 0), "a: b\n");
        assert_eq!(rendered(t, 1), "a: \"c: d\"\n");
        // Without an else, the block is always there.
        assert_eq!(rendered("{{ if .x }}a: 1{{ end }}\n", 3), "a: 1\n");
    }
}
