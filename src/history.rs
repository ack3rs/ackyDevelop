//! Back and forward through the files you've had showing (#75), like a
//! browser: each file you move to is a step, and going back then showing
//! another file drops the steps ahead. A step remembers the line you were
//! on, so going back returns there. Files closed since are skipped.

use std::path::{Path, PathBuf};

/// The most steps kept.
const KEPT: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub path: PathBuf,
    /// 0-based: where the caret was when you left.
    pub line: usize,
}

#[derive(Debug, Default)]
pub struct History {
    steps: Vec<Step>,
    /// The step showing now.
    at: usize,
}

impl History {
    /// `path` is showing, with the caret on `line`. Called every frame:
    /// cheap when it's the same file. True when it's a new step, so the
    /// buttons drawn before it need drawing again.
    pub fn showing(&mut self, path: &Path, line: usize) -> bool {
        if let Some(step) = self.steps.get_mut(self.at)
            && step.path == path
        {
            step.line = line;
            return false;
        }
        self.steps.truncate(self.at + 1);
        self.steps.push(Step {
            path: path.to_path_buf(),
            line,
        });
        if self.steps.len() > KEPT {
            self.steps.remove(0);
        }
        self.at = self.steps.len() - 1;
        true
    }

    /// Where Back would go, of the files `open` says are still open.
    pub fn peek_back(&self, open: impl Fn(&Path) -> bool) -> Option<&Step> {
        self.find_back(open).map(|i| &self.steps[i])
    }

    /// Where Forward would go.
    pub fn peek_forward(&self, open: impl Fn(&Path) -> bool) -> Option<&Step> {
        self.find_forward(open).map(|i| &self.steps[i])
    }

    /// Step back. The caller shows the file it returns.
    pub fn back(&mut self, open: impl Fn(&Path) -> bool) -> Option<Step> {
        let i = self.find_back(open)?;
        self.at = i;
        Some(self.steps[i].clone())
    }

    /// Step forward.
    pub fn forward(&mut self, open: impl Fn(&Path) -> bool) -> Option<Step> {
        let i = self.find_forward(open)?;
        self.at = i;
        Some(self.steps[i].clone())
    }

    /// A file was renamed or moved: its steps follow it.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        for step in &mut self.steps {
            if let Some(path) = crate::file_ops::relocated(&step.path, from, to) {
                step.path = path;
            }
        }
    }

    fn current(&self) -> Option<&Path> {
        self.steps.get(self.at).map(|s| s.path.as_path())
    }

    /// A step worth going to: still open, and not the file showing.
    fn usable(&self, i: usize, open: &impl Fn(&Path) -> bool) -> bool {
        let path = &self.steps[i].path;
        Some(path.as_path()) != self.current() && open(path)
    }

    fn find_back(&self, open: impl Fn(&Path) -> bool) -> Option<usize> {
        (0..self.at.min(self.steps.len()))
            .rev()
            .find(|&i| self.usable(i, &open))
    }

    fn find_forward(&self, open: impl Fn(&Path) -> bool) -> Option<usize> {
        (self.at + 1..self.steps.len()).find(|&i| self.usable(i, &open))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(_: &Path) -> bool {
        true
    }

    fn went(step: Option<Step>) -> Option<(String, usize)> {
        step.map(|s| (s.path.display().to_string(), s.line))
    }

    #[test]
    fn goes_back_and_forward_to_the_line_you_left() {
        let mut h = History::default();
        assert!(h.peek_back(all).is_none());
        h.showing(Path::new("a"), 3);
        h.showing(Path::new("a"), 7);
        h.showing(Path::new("b"), 0);
        assert!(h.peek_forward(all).is_none());
        assert_eq!(went(h.back(all)), Some(("a".into(), 7)));
        // The app shows it: the same file, so nothing new.
        h.showing(Path::new("a"), 7);
        assert!(h.peek_back(all).is_none());
        assert_eq!(went(h.forward(all)), Some(("b".into(), 0)));
    }

    #[test]
    fn showing_another_file_drops_the_steps_ahead() {
        let mut h = History::default();
        for f in ["a", "b", "c"] {
            h.showing(Path::new(f), 0);
        }
        h.back(all);
        h.back(all);
        h.showing(Path::new("d"), 0);
        assert!(h.peek_forward(all).is_none());
        assert_eq!(went(h.back(all)), Some(("a".into(), 0)));
    }

    #[test]
    fn skips_closed_files_and_the_file_showing() {
        let mut h = History::default();
        for f in ["a", "b", "a", "c"] {
            h.showing(Path::new(f), 0);
        }
        let open = |p: &Path| p != Path::new("a");
        assert_eq!(h.peek_back(open).map(|s| s.path.clone()), Some("b".into()));
        h.back(open);
        // From b, only a is behind, and it's closed.
        assert!(h.peek_back(open).is_none());
        // a, then b again: going back from a doesn't land on a.
        let mut h = History::default();
        for f in ["b", "a", "a2"] {
            h.showing(Path::new(f), 0);
        }
        h.showing(Path::new("a"), 0);
        assert_eq!(went(h.back(all)), Some(("a2".into(), 0)));
    }

    #[test]
    fn keeps_the_last_hundred() {
        let mut h = History::default();
        for i in 0..150 {
            h.showing(Path::new(&i.to_string()), 0);
        }
        let mut n = 0;
        while h.back(all).is_some() {
            n += 1;
        }
        assert_eq!(n, KEPT - 1);
    }

    #[test]
    fn follows_a_rename() {
        let mut h = History::default();
        h.showing(Path::new("/p/a.go"), 4);
        h.showing(Path::new("/p/b.go"), 0);
        h.moved(Path::new("/p/a.go"), Path::new("/p/c.go"));
        assert_eq!(went(h.back(all)), Some(("/p/c.go".into(), 4)));
    }
}
