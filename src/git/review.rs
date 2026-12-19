//! Read-only snapshots used by the diff viewer and annotation gutter.
use super::{git, git_path, text};
use std::{
    collections::BTreeSet,
    ops::Range,
    path::{Path, PathBuf},
};

/// Commits are resolved once when the viewer opens, including branch names.
pub struct Comparison {
    pub root: PathBuf,
    pub left: String,
    pub right: Option<String>,
    pub files: BTreeSet<PathBuf>,
}

/// Compare with this to see a whole file as new. A ref can't have a space.
pub const NO_FILE: &str = "No file";

fn revision(top: &Path, name: &str) -> Result<String, String> {
    git(
        top,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{name}^{{commit}}"),
        ],
    )
    .map(text)
}

fn paths(bytes: &[u8]) -> impl Iterator<Item = PathBuf> + '_ {
    bytes.split(|b| *b == 0).filter(|b| !b.is_empty()).map(|b| {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            PathBuf::from(std::ffi::OsStr::from_bytes(b))
        }
        #[cfg(not(unix))]
        {
            PathBuf::from(String::from_utf8_lossy(b).as_ref())
        }
    })
}

impl Comparison {
    pub fn load(top: &Path, left: &str, right: Option<&str>) -> Result<Self, String> {
        // Resolve branch names once: a moving branch must not quietly rewrite
        // the comparison mid-review.
        let nothing = || git(top, &["hash-object", "-t", "tree", "--stdin"]).map(text);
        let base = match revision(top, left) {
            _ if left == NO_FILE => nothing()?,
            Ok(id) => id,
            Err(_) if left == "HEAD" && git(top, &["symbolic-ref", "-q", "HEAD"]).is_ok() => {
                nothing()?
            }
            Err(e) => return Err(e),
        };
        let right = right.map(|name| revision(top, name)).transpose()?;
        let mut args = vec![
            "diff",
            "--no-ext-diff",
            "--name-only",
            "--no-renames",
            "-z",
            &base,
        ];
        args.extend(right.as_deref());
        args.push("--");
        let mut files: BTreeSet<_> = paths(&git(top, &args)?).collect();
        if right.is_none() {
            files.extend(paths(&git(
                top,
                &["ls-files", "--others", "--exclude-standard", "-z"],
            )?));
        }
        Ok(Self {
            root: top.to_owned(),
            left: base,
            right,
            files,
        })
    }
}

fn relative<'a>(top: &Path, path: &'a Path) -> Result<&'a Path, String> {
    path.strip_prefix(top)
        .map_err(|_| "File is outside the repository".into())
}

fn blob(top: &Path, rev: &str, rel: &Path) -> Result<Option<Vec<u8>>, String> {
    let entry = git_path(
        top,
        &["--literal-pathspecs", "ls-tree", "-l", "-z", rev, "--"],
        Some(rel),
    )?;
    if entry.is_empty() {
        return Ok(None);
    }
    let header = std::str::from_utf8(entry.split(|b| *b == b'\t').next().unwrap_or_default())
        .unwrap_or_default();
    let mut fields = header.split_whitespace();
    fields.next();
    if fields.next() != Some("blob") {
        return Err("This entry is not a file".into());
    }
    let id = fields.next().ok_or("Missing Git object ID")?;
    if fields
        .next()
        .and_then(|n| n.parse::<u64>().ok())
        .is_some_and(|n| n > crate::panels::editor::MAX_FILE_BYTES)
    {
        return Err("File exceeds the editor’s 20 MB limit".into());
    }
    git(top, &["cat-file", "blob", id]).map(Some)
}

fn working(top: &Path, path: &Path) -> Result<Option<Vec<u8>>, String> {
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        other => other.map_err(|e| e.to_string())?,
    };
    if !path
        .parent()
        .and_then(|p| p.canonicalize().ok())
        .is_some_and(|p| p.starts_with(top))
    {
        return Err("File is outside the repository".into());
    }
    if meta.is_symlink() {
        return std::fs::read_link(path)
            .map(|p| Some(p.as_os_str().as_encoded_bytes().to_vec()))
            .map_err(|e| e.to_string());
    }
    if !meta.is_file() {
        return Err("This entry is not a file".into());
    }
    if meta.len() > crate::panels::editor::MAX_FILE_BYTES {
        return Err("File exceeds the editor’s 20 MB limit".into());
    }
    std::fs::read(path).map(Some).map_err(|e| e.to_string())
}

pub struct Diff {
    pub left_missing: bool,
    pub right_missing: bool,
    pub rows: Vec<(Option<usize>, Option<usize>, bool)>,
    pub old: Vec<String>,
    pub new: Vec<String>,
}

/// One run of changed lines: where it is in `Diff::rows`, and its lines on
/// each side (empty for an addition or a deletion, placed where the other
/// side's lines would go).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub rows: Range<usize>,
    pub old: Range<usize>,
    pub new: Range<usize>,
}

impl Diff {
    /// The runs of changed rows, in order.
    pub fn changes(&self) -> Vec<Change> {
        let mut out: Vec<Change> = Vec::new();
        // The next line on each side.
        let (mut old, mut new) = (0, 0);
        let mut in_change = false;
        for (i, &(a, b, changed)) in self.rows.iter().enumerate() {
            if changed && !in_change {
                out.push(Change {
                    rows: i..i,
                    old: old..old,
                    new: new..new,
                });
            }
            in_change = changed;
            old += usize::from(a.is_some());
            new += usize::from(b.is_some());
            if changed && let Some(c) = out.last_mut() {
                (c.rows.end, c.old.end, c.new.end) = (i + 1, old, new);
            }
        }
        out
    }

    /// The edit to the new side's text that puts a change back as it was:
    /// (char range, the old lines exactly, line endings included).
    pub fn rollback(&self, change: &Change) -> (Range<usize>, String) {
        let chars = |lines: &[String]| lines.iter().map(|l| l.chars().count()).sum::<usize>();
        let start = chars(&self.new[..change.new.start]);
        let end = start + chars(&self.new[change.new.clone()]);
        (start..end, self.old[change.old.clone()].concat())
    }

    pub fn load(
        top: &Path,
        path: &Path,
        left: &str,
        right: Option<&str>,
        buffer: Option<String>,
    ) -> Result<Self, String> {
        let rel = relative(top, path)?;
        let decode = |b: Vec<u8>| {
            String::from_utf8(b)
                .ok()
                .filter(|s| !s.contains('\0'))
                .ok_or_else(|| "Binary file: text comparison is unavailable".to_owned())
        };
        let old = blob(top, left, rel)?;
        let new = match (right, buffer) {
            (Some(r), _) => blob(top, r, rel)?,
            (None, Some(s)) => Some(s.into_bytes()),
            (None, None) => working(top, path)?,
        };
        let (left_missing, right_missing) = (old.is_none(), new.is_none());
        let (old, new) = (
            decode(old.unwrap_or_default())?,
            decode(new.unwrap_or_default())?,
        );
        let lines = |s: &str| {
            s.split_inclusive('\n')
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let (old, new) = (lines(&old), lines(&new));
        let ops = similar::capture_diff_slices_deadline(
            similar::Algorithm::Myers,
            &old,
            &new,
            Some(std::time::Instant::now() + std::time::Duration::from_millis(250)),
        );
        let mut rows = Vec::new();
        for op in ops {
            let (a, b) = (op.old_range(), op.new_range());
            for i in 0..a.len().max(b.len()) {
                rows.push((
                    (i < a.len()).then_some(a.start + i),
                    (i < b.len()).then_some(b.start + i),
                    op.tag() != similar::DiffTag::Equal,
                ));
            }
        }
        Ok(Self {
            old,
            new,
            rows,
            left_missing,
            right_missing,
        })
    }
}

pub fn blame(top: &Path, path: &Path, head: Option<&str>) -> Result<Vec<String>, String> {
    let rel = relative(top, path)?;
    let Some(head) = head else { return Ok(vec![]) };
    if git_path(
        top,
        &["--literal-pathspecs", "ls-tree", "-z", head, "--"],
        Some(rel),
    )?
    .is_empty()
    {
        return Ok(vec![]);
    }
    let data = git_path(
        top,
        &[
            "--literal-pathspecs",
            "blame",
            "--line-porcelain",
            head,
            "--",
        ],
        Some(rel),
    )?;
    let mut result = Vec::new();
    let mut hash = "";
    let mut author = "";
    let output = String::from_utf8_lossy(&data);
    for line in output.lines() {
        if let Some(a) = line.strip_prefix("author ") {
            author = a
        } else if line.starts_with('\t') {
            result.push(format!("{hash} {author}"))
        } else if let Some(id) = line.split_whitespace().next()
            && id.len() >= 40
            && id.bytes().all(|b| b.is_ascii_hexdigit())
        {
            hash = &id[..8]
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::{git_isolated, repo};
    use std::fs;

    #[test]
    fn compares_commits_disk_and_unsaved_text_without_touching_the_index() {
        let dir = repo("review-sources");
        let top = dir.path().canonicalize().unwrap();
        let file = top.join("main.go");
        git_isolated(&top, &["branch", "baseline"]);
        fs::write(&file, "committed\n").unwrap();
        git_isolated(&top, &["commit", "-qam", "second"]);
        fs::write(&file, "staged\n").unwrap();
        git_isolated(&top, &["add", "main.go"]);
        fs::write(&file, "disk\n").unwrap();
        let compare = Comparison::load(&top, "baseline", Some("main")).unwrap();
        assert!(compare.files.contains(Path::new("main.go")));
        let branch = Diff::load(
            &top,
            &file,
            &compare.left,
            compare.right.as_deref(),
            Some("ignored".into()),
        )
        .unwrap();
        assert_eq!(branch.new, ["committed\n"]);
        let disk = Diff::load(&top, &file, "HEAD", None, None).unwrap();
        assert_eq!(disk.old, ["committed\n"]);
        assert_eq!(disk.new, ["disk\n"]);
        let live = Diff::load(&top, &file, "HEAD", None, Some("unsaved\n".into())).unwrap();
        assert_eq!(live.new, ["unsaved\n"]);
        assert_eq!(git(&top, &["show", ":main.go"]).unwrap(), b"staged\n");
        let head = revision(&top, "HEAD").unwrap();
        assert_eq!(
            blame(&top, &file, Some(&head)).unwrap(),
            [format!("{} Test", &head[..8])]
        );
    }

    /// Rolling back every change, last first, gives the old text exactly;
    /// rolling back one leaves the others.
    #[test]
    fn rollback_restores_the_old_text_exactly() {
        let dir = repo("review-rollback");
        let top = dir.path().canonicalize().unwrap();
        let file = top.join("main.go");
        let apply = |text: &str, (range, with): (Range<usize>, String)| {
            let chars: Vec<char> = text.chars().collect();
            let part = |r: &[char]| r.iter().collect::<String>();
            part(&chars[..range.start]) + &with + &part(&chars[range.end..])
        };
        for (old, new, changes) in [
            ("a\nb\nc\n", "a\nB\nc\n", 1),
            ("é\nb\nc\nd\n", "É\nb\nc\nD\n", 2), // chars, not bytes
            ("a\nb\nc\n", "a\nc\n", 1),
            ("a\nb\n", "new\na\nb\nmore\n", 2),
            ("a\nb\n", "b\n", 1),
            ("a\nb\n", "a\n", 1),
            ("a\nb", "a\nb\nc\n", 1), // no newline at the old end
            ("a\nb\n", "a\nb", 1),    // or at the new one
            ("a\r\nb\r\nc\r\n", "a\r\nB\r\nc\r\n", 1),
            ("a\r\nb\r\n", "a\nb\r\n", 1), // only the line ending
            ("a\n", "", 1),
            ("", "a\n", 1),
        ] {
            fs::write(&file, old).unwrap();
            git_isolated(&top, &["add", "."]);
            git_isolated(&top, &["commit", "-q", "--allow-empty", "-m", "old"]);
            let diff = Diff::load(&top, &file, "HEAD", None, Some(new.into())).unwrap();
            let found = diff.changes();
            assert_eq!(found.len(), changes, "{old:?} to {new:?}");
            let back = found
                .iter()
                .rev()
                .fold(new.to_owned(), |t, c| apply(&t, diff.rollback(c)));
            assert_eq!(back, old, "from {new:?}");
        }
        fs::write(&file, "a\nb\nc\n").unwrap();
        git_isolated(&top, &["commit", "-qam", "three"]);
        let new = "A\nb\nC\n";
        let diff = Diff::load(&top, &file, "HEAD", None, Some(new.into())).unwrap();
        let first = diff.rollback(&diff.changes()[0]);
        assert_eq!(apply(new, first), "a\nb\nC\n");
    }

    #[test]
    fn new_deleted_binary_and_unborn_paths() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        git_isolated(&top, &["init", "-q", "-b", "main"]);
        let file = top.join("literal [file].txt");
        fs::write(&file, "first\nsecond").unwrap();
        let fresh = Comparison::load(&top, "HEAD", None).unwrap();
        assert!(fresh.files.contains(Path::new("literal [file].txt")));
        let added = Diff::load(&top, &file, &fresh.left, None, None).unwrap();
        assert!(added.old.is_empty());
        assert_eq!(added.rows, [(None, Some(0), true), (None, Some(1), true)]);
        git_isolated(&top, &["add", "."]);
        git_isolated(&top, &["commit", "-qm", "first"]);
        fs::remove_file(&file).unwrap();
        let deleted = Comparison::load(&top, "HEAD", None).unwrap();
        assert!(deleted.files.contains(Path::new("literal [file].txt")));
        let removed = Diff::load(&top, &file, &deleted.left, None, None).unwrap();
        assert!(removed.new.is_empty());
        assert_eq!(removed.old, added.new);
        fs::write(&file, [0, 1, 2]).unwrap();
        assert!(
            matches!(Diff::load(&top,&file,&deleted.left,None,None),Err(e) if e.contains("Binary"))
        );
    }
}
