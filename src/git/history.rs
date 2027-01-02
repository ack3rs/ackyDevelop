//! The Git log (#17): commits with their parents and refs, filtered by
//! branch, author, path and text, laid out as a graph; and one commit's
//! details.

use std::path::Path;

use super::{git, text};

/// One commit in the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    pub short: String,
    pub parents: Vec<String>,
    pub author: String,
    pub when: String,
    /// Branches and tags pointing here.
    pub refs: Vec<Ref>,
    pub subject: String,
}

/// A branch or tag on a commit, by kind (for its badge's colour).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ref {
    pub name: String,
    pub kind: RefKind,
    /// HEAD is on this branch.
    pub head: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    Local,
    Remote,
    Tag,
    /// A detached HEAD.
    Head,
}

/// `HEAD -> refs/heads/main`, `refs/remotes/origin/main`, `tag: refs/tags/v1`.
fn parse_ref(raw: &str) -> Option<Ref> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let (head, raw) = match raw.strip_prefix("HEAD -> ") {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    let raw = raw.strip_prefix("tag: ").unwrap_or(raw);
    let (kind, name) = if let Some(n) = raw.strip_prefix("refs/heads/") {
        (RefKind::Local, n)
    } else if let Some(n) = raw.strip_prefix("refs/remotes/") {
        if n.ends_with("/HEAD") {
            return None;
        }
        (RefKind::Remote, n)
    } else if let Some(n) = raw.strip_prefix("refs/tags/") {
        (RefKind::Tag, n)
    } else if raw == "HEAD" {
        (RefKind::Head, "HEAD")
    } else {
        (RefKind::Local, raw)
    };
    Some(Ref {
        name: name.to_owned(),
        kind,
        head,
    })
}

/// What to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// A branch (or any revision); None: every branch.
    pub branch: Option<String>,
    pub author: String,
    /// Only commits touching this path (relative to the repository).
    pub path: String,
    /// Words in the message (case-insensitive), or a hash prefix.
    pub text: String,
}

/// Most commits listed.
pub const LIMIT: usize = 1000;

/// The commits, and the branches left out because they point at a commit
/// that's missing (#161): one broken ref no longer empties the whole log.
pub fn log(top: &Path, filter: &Filter) -> Result<(Vec<Commit>, Vec<String>), String> {
    let limit = format!("-n{LIMIT}");
    let mut args: Vec<String> = vec![
        "log".into(),
        "--topo-order".into(),
        "--decorate=full".into(),
        "--format=%H%x1f%P%x1f%an%x1f%ar%x1f%D%x1f%s".into(),
        limit,
    ];
    match &filter.branch {
        Some(b) => args.push(b.clone()),
        None => args.push("--all".into()),
    }
    if !filter.author.trim().is_empty() {
        args.push(format!("--author={}", filter.author.trim()));
        args.push("--regexp-ignore-case".into());
    }
    let words = filter.text.trim();
    let is_hash = words.len() >= 4 && words.chars().all(|c| c.is_ascii_hexdigit());
    if !words.is_empty() && !is_hash {
        args.push(format!("--grep={words}"));
        args.push("--regexp-ignore-case".into());
        args.push("--fixed-strings".into());
    }
    args.push("--".into());
    if !filter.path.trim().is_empty() {
        args.push(filter.path.trim().into());
    }
    // A file called `[id].html` is that file, not a pattern.
    let path = filter.path.trim();
    if !path.is_empty() && top.join(path).symlink_metadata().is_ok() {
        args.insert(0, "--literal-pathspecs".into());
    }
    let mut skipped: Vec<String> = Vec::new();
    let out = loop {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        match git(top, &refs) {
            Ok(out) => break out,
            // A repository with no commits yet.
            Err(e) if e.contains("does not have any commits") => {
                return Ok((Vec::new(), skipped));
            }
            Err(e) => {
                // `--exclude` applies to the `--all` after it.
                let bad = e
                    .lines()
                    .find_map(|l| l.trim().strip_prefix("fatal: bad object refs/"))
                    .map(|r| format!("refs/{}", r.trim()));
                match (bad, args.iter().position(|a| a == "--all")) {
                    (Some(bad), Some(all)) if skipped.len() < 20 && !skipped.contains(&bad) => {
                        args.insert(all, format!("--exclude={bad}"));
                        skipped.push(bad);
                    }
                    _ => return Err(e),
                }
            }
        }
    };
    let mut commits: Vec<Commit> = String::from_utf8_lossy(&out)
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split('\u{1f}').collect();
            let [hash, parents, author, when, refs, subject] = f[..] else {
                return None;
            };
            Some(Commit {
                hash: hash.into(),
                short: hash.chars().take(8).collect(),
                parents: parents.split_whitespace().map(str::to_owned).collect(),
                author: author.into(),
                when: when.into(),
                refs: refs.split(", ").filter_map(parse_ref).collect(),
                subject: subject.into(),
            })
        })
        .collect();
    if is_hash {
        let prefix = words.to_ascii_lowercase();
        commits.retain(|c| c.hash.starts_with(&prefix));
    }
    let skipped = skipped
        .iter()
        .map(|r| {
            let r = r.strip_prefix("refs/heads/").unwrap_or(r);
            r.strip_prefix("refs/").unwrap_or(r).to_owned()
        })
        .collect();
    Ok((commits, skipped))
}

/// One row of the graph: the commit's lane, the lanes passing through, and
/// the lines from this row to the next (from lane, to lane).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GraphRow {
    pub lane: usize,
    /// Lines leaving this row downwards: (lane here, lane in the next row).
    pub edges: Vec<(usize, usize)>,
    /// Lanes entering this row from above.
    pub incoming: Vec<usize>,
    pub width: usize,
}

/// Lay commits (in log order, newest first) out in lanes. Each lane waits
/// for one commit hash; a commit takes the leftmost lane waiting for it,
/// hands it to its first parent, and opens lanes for the others.
pub fn graph(commits: &[Commit]) -> Vec<GraphRow> {
    let mut lanes: Vec<Option<String>> = Vec::new();
    let mut rows = Vec::with_capacity(commits.len());
    for c in commits {
        let incoming: Vec<usize> = lanes
            .iter()
            .enumerate()
            .filter(|(_, l)| l.is_some())
            .map(|(i, _)| i)
            .collect();
        // The lanes waiting for this commit (several when branches merge
        // into it); the first keeps it.
        let waiting: Vec<usize> = lanes
            .iter()
            .enumerate()
            .filter(|(_, l)| l.as_deref() == Some(c.hash.as_str()))
            .map(|(i, _)| i)
            .collect();
        let lane = match waiting.first() {
            Some(&l) => l,
            None => match lanes.iter().position(Option::is_none) {
                Some(free) => free,
                None => {
                    lanes.push(None);
                    lanes.len() - 1
                }
            },
        };
        for &l in waiting.iter().skip(1) {
            lanes[l] = None;
        }
        let mut edges = Vec::new();
        // Lanes passing straight through.
        for (i, l) in lanes.iter().enumerate() {
            if l.is_some() && i != lane && !waiting.contains(&i) {
                edges.push((i, i));
            }
        }
        // Parents.
        lanes[lane] = None;
        for (n, parent) in c.parents.iter().enumerate() {
            let target =
                if let Some(existing) = lanes.iter().position(|l| l.as_deref() == Some(parent)) {
                    existing
                } else if n == 0 {
                    lanes[lane] = Some(parent.clone());
                    lane
                } else {
                    match lanes.iter().position(Option::is_none) {
                        Some(free) => {
                            lanes[free] = Some(parent.clone());
                            free
                        }
                        None => {
                            lanes.push(Some(parent.clone()));
                            lanes.len() - 1
                        }
                    }
                };
            edges.push((lane, target));
        }
        while lanes.last().is_some_and(Option::is_none) {
            lanes.pop();
        }
        let width = edges
            .iter()
            .flat_map(|(a, b)| [*a, *b])
            .chain(incoming.iter().copied())
            .chain([lane])
            .max()
            .map_or(1, |m| m + 1);
        rows.push(GraphRow {
            lane,
            edges,
            incoming,
            width,
        });
    }
    rows
}

/// One commit's details.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Details {
    pub hash: String,
    pub author: String,
    pub email: String,
    pub date: String,
    pub message: String,
    pub parents: Vec<String>,
    /// (status letter, path) changed against the first parent.
    pub files: Vec<(String, String)>,
}

pub fn details(top: &Path, hash: &str) -> Result<Details, String> {
    let out = text(git(
        top,
        &[
            "show",
            "--first-parent",
            "-m",
            "--name-status",
            "--no-renames",
            "--format=%H%x1f%an%x1f%ae%x1f%ad%x1f%P%x1f%B%x1e",
            hash,
        ],
    )?);
    let (head, files) = out.split_once('\u{1e}').unwrap_or((&out, ""));
    let f: Vec<&str> = head.splitn(6, '\u{1f}').collect();
    let [hash, author, email, date, parents, message] = f[..] else {
        return Err("Couldn't read the commit".to_owned());
    };
    Ok(Details {
        hash: hash.into(),
        author: author.into(),
        email: email.into(),
        date: date.into(),
        message: message.trim().into(),
        parents: parents.split_whitespace().map(str::to_owned).collect(),
        files: files
            .lines()
            .filter_map(|l| {
                let (s, p) = l.split_once('\t')?;
                Some((s.into(), p.into()))
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::{git_isolated, repo};
    use std::fs;

    fn c(hash: &str, parents: &[&str]) -> Commit {
        Commit {
            hash: hash.into(),
            short: hash.into(),
            parents: parents.iter().map(|p| p.to_string()).collect(),
            author: String::new(),
            when: String::new(),
            refs: Vec::new(),
            subject: String::new(),
        }
    }

    #[test]
    fn refs_are_told_apart_by_their_full_names() {
        let kinds: Vec<(String, RefKind, bool)> = [
            "HEAD -> refs/heads/main",
            "refs/heads/feat/login",
            "refs/remotes/origin/feat/login",
            "refs/remotes/origin/HEAD",
            "tag: refs/tags/v0.1",
        ]
        .iter()
        .chain(&[""])
        .filter_map(|r| parse_ref(r))
        .map(|r| (r.name, r.kind, r.head))
        .collect();
        assert_eq!(
            kinds,
            [
                ("main".into(), RefKind::Local, true),
                ("feat/login".into(), RefKind::Local, false),
                ("origin/feat/login".into(), RefKind::Remote, false),
                ("v0.1".into(), RefKind::Tag, false),
            ]
        );
    }

    #[test]
    fn a_merge_opens_and_closes_a_lane() {
        // m merges b into a; both come from root.
        //   m
        //   |\
        //   a b
        //   |/
        //   root
        let rows = graph(&[
            c("m", &["a", "b"]),
            c("a", &["root"]),
            c("b", &["root"]),
            c("root", &[]),
        ]);
        assert_eq!(rows[0].lane, 0);
        assert_eq!(rows[0].edges, [(0, 0), (0, 1)], "two parents, two lines");
        assert_eq!(rows[1].lane, 0);
        assert!(rows[1].edges.contains(&(1, 1)), "b's lane passes a");
        assert_eq!(rows[2].lane, 1);
        assert_eq!(rows[2].edges, [(0, 0), (1, 0)], "b joins root's lane");
        assert_eq!(rows[3].lane, 0);
        assert!(rows[3].edges.is_empty());
        assert_eq!(rows[0].width, 2);
    }

    #[test]
    fn a_path_that_exists_is_taken_literally() {
        let dir = repo("acky-log-literal-");
        let top = dir.path().canonicalize().unwrap();
        for f in ["[a].go", "a.go"] {
            fs::write(top.join(f), "x\n").unwrap();
            git_isolated(&top, &["add", "."]);
            git_isolated(&top, &["commit", "-qm", f]);
        }
        let subjects = |path: &str| -> Vec<String> {
            let path = path.into();
            let found = log(
                &top,
                &Filter {
                    path,
                    ..Default::default()
                },
            )
            .unwrap();
            found.0.into_iter().map(|c| c.subject).collect()
        };
        assert_eq!(subjects("[a].go"), ["[a].go"]);
        assert_eq!(subjects("*a*.go").len(), 3, "typed patterns still work");
    }

    #[test]
    fn log_filters_and_details() {
        let dir = repo("acky-log-");
        let top = dir.path().canonicalize().unwrap();
        git_isolated(&top, &["switch", "-q", "-c", "feat"]);
        fs::write(top.join("feat.txt"), "f\n").unwrap();
        git_isolated(&top, &["add", "."]);
        git_isolated(
            &top,
            &[
                "-c",
                "user.name=Fran",
                "-c",
                "user.email=fran@example.org",
                "commit",
                "-qm",
                "Add the feature",
            ],
        );
        git_isolated(&top, &["switch", "-q", "main"]);
        fs::write(top.join("main.go"), "package main // fix\n").unwrap();
        git_isolated(&top, &["commit", "-qam", "Fix main"]);
        git_isolated(
            &top,
            &["merge", "-q", "--no-ff", "-m", "Merge feat", "feat"],
        );
        let (all, skipped) = log(&top, &Filter::default()).unwrap();
        assert!(skipped.is_empty());
        assert_eq!(all.len(), 4);
        let merge = &all[0];
        assert_eq!(merge.subject, "Merge feat");
        assert_eq!(merge.parents.len(), 2, "both parents of the merge");
        assert!(
            merge.refs.contains(&Ref {
                name: "main".into(),
                kind: RefKind::Local,
                head: true
            }),
            "{:?}",
            merge.refs
        );
        let only = |f: Filter| -> Vec<String> {
            log(&top, &f)
                .unwrap()
                .0
                .into_iter()
                .map(|c| c.subject)
                .collect()
        };
        assert_eq!(
            only(Filter {
                author: "fran".into(),
                ..Default::default()
            }),
            ["Add the feature"]
        );
        assert_eq!(
            only(Filter {
                path: "feat.txt".into(),
                ..Default::default()
            }),
            ["Add the feature"]
        );
        assert_eq!(
            only(Filter {
                text: "FIX".into(),
                ..Default::default()
            }),
            ["Fix main"]
        );
        assert_eq!(
            only(Filter {
                branch: Some("feat".into()),
                author: "Test".into(),
                ..Default::default()
            }),
            ["first"],
            "branch and author together"
        );
        assert_eq!(
            only(Filter {
                text: merge.short.clone(),
                ..Default::default()
            }),
            ["Merge feat"],
            "a hash prefix"
        );
        let d = details(&top, &merge.hash).unwrap();
        assert_eq!(d.parents.len(), 2);
        assert_eq!(
            d.files,
            [("A".to_owned(), "feat.txt".to_owned())],
            "against the first parent"
        );
    }
}
