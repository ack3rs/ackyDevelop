//! Pull requests, read from `gh` and acted on through it. Pure: the rows
//! parsed from `gh pr list --json`, the arguments for each tab and each
//! action, and how long ago something happened. Running `gh` is the
//! panel's job (`panels::pull_requests`).

use serde::Deserialize;

use crate::settings::MergeMethod;

/// What `gh pr list --json` is asked for.
pub const FIELDS: &str =
    "number,title,headRefName,author,isDraft,reviewDecision,statusCheckRollup,updatedAt,url";

/// The most open pull requests listed.
const OPEN_LIMIT: &str = "100";
/// The most closed (and merged) ones listed.
const CLOSED_LIMIT: &str = "30";

/// One pull request, as a row in the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    /// The branch it would merge (`headRefName`).
    pub branch: String,
    /// The author's login.
    pub author: String,
    pub is_draft: bool,
    pub url: String,
    /// When it last changed, as GitHub gives it (RFC 3339, UTC).
    pub updated_at: String,
    pub checks: Checks,
    pub review: Review,
}

/// Its checks, all told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checks {
    None,
    Running,
    Passed,
    /// How many failed.
    Failed(usize),
}

/// Where its review stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Review {
    None,
    Wanted,
    Approved,
    ChangesRequested,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    number: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    head_ref_name: String,
    #[serde(default)]
    author: Option<Author>,
    #[serde(default)]
    is_draft: bool,
    #[serde(default)]
    review_decision: Option<String>,
    #[serde(default)]
    status_check_rollup: Option<Vec<Check>>,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    url: String,
}

#[derive(Deserialize)]
struct Author {
    #[serde(default)]
    login: String,
}

/// A check run (`status` and `conclusion`) or a commit status (`state`).
#[derive(Deserialize)]
struct Check {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    state: Option<String>,
}

impl Check {
    fn failed(&self) -> bool {
        let word = self.conclusion.as_deref().or(self.state.as_deref());
        matches!(
            word,
            Some(
                "FAILURE"
                    | "ERROR"
                    | "CANCELLED"
                    | "TIMED_OUT"
                    | "ACTION_REQUIRED"
                    | "STARTUP_FAILURE"
            )
        )
    }

    fn running(&self) -> bool {
        match (&self.state, &self.status) {
            (Some(state), _) => matches!(state.as_str(), "PENDING" | "EXPECTED"),
            (None, Some(status)) => status != "COMPLETED",
            (None, None) => self.conclusion.as_deref().is_none_or(str::is_empty),
        }
    }
}

fn checks_of(rollup: &[Check]) -> Checks {
    let failed = rollup.iter().filter(|c| c.failed()).count();
    if rollup.is_empty() {
        Checks::None
    } else if failed > 0 {
        Checks::Failed(failed)
    } else if rollup.iter().any(Check::running) {
        Checks::Running
    } else {
        Checks::Passed
    }
}

fn review_of(decision: Option<&str>) -> Review {
    match decision {
        Some("APPROVED") => Review::Approved,
        Some("CHANGES_REQUESTED") => Review::ChangesRequested,
        Some("REVIEW_REQUIRED") => Review::Wanted,
        _ => Review::None,
    }
}

/// The rows from `gh pr list --json FIELDS`.
pub fn parse(json: &[u8]) -> Result<Vec<PullRequest>, String> {
    let raw: Vec<Raw> =
        serde_json::from_slice(json).map_err(|e| format!("Couldn't read gh's answer: {e}"))?;
    Ok(raw
        .into_iter()
        .map(|r| PullRequest {
            number: r.number,
            title: r.title,
            branch: r.head_ref_name,
            author: r.author.map(|a| a.login).unwrap_or_default(),
            is_draft: r.is_draft,
            url: r.url,
            updated_at: r.updated_at,
            checks: checks_of(r.status_check_rollup.as_deref().unwrap_or_default()),
            review: review_of(r.review_decision.as_deref()),
        })
        .collect())
}

/// The panel's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Open,
    Mine,
    ToReview,
    Closed,
}

impl Tab {
    pub const ALL: [Self; 4] = [Self::Open, Self::Mine, Self::ToReview, Self::Closed];

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Mine => "Mine",
            Self::ToReview => "To review",
            Self::Closed => "Closed",
        }
    }

    /// What the panel says when the tab has nothing.
    pub fn empty(self) -> &'static str {
        match self {
            Self::Open => "No open pull requests",
            Self::Mine => "None of yours",
            Self::ToReview => "Nothing to review",
            Self::Closed => "No closed pull requests",
        }
    }
}

/// `gh` arguments listing a tab.
pub fn list_args(tab: Tab) -> Vec<String> {
    let mut args = vec!["pr", "list"];
    args.extend(match tab {
        Tab::Open => ["--state", "open", "--limit", OPEN_LIMIT].as_slice(),
        Tab::Mine => &["--state", "open", "--author", "@me", "--limit", OPEN_LIMIT],
        Tab::ToReview => &[
            "--state",
            "open",
            "--search",
            "review-requested:@me",
            "--limit",
            OPEN_LIMIT,
        ],
        Tab::Closed => &["--state", "closed", "--limit", CLOSED_LIMIT],
    });
    args.extend(["--json", FIELDS]);
    args.into_iter().map(str::to_owned).collect()
}

/// Something done to a pull request (or the repository's, for
/// [`PrAction::CreateWeb`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrAction {
    Checkout(u64),
    Approve(u64),
    RequestChanges(u64, String),
    Comment(u64, String),
    Merge {
        number: u64,
        method: MergeMethod,
        delete_branch: bool,
    },
    Ready(u64),
    Close(u64),
    /// Start a new pull request on GitHub, in the browser.
    CreateWeb,
}

impl PrAction {
    /// The Activity line once it's done.
    pub fn done(&self) -> String {
        match self {
            Self::Checkout(n) => format!("Checked out #{n}"),
            Self::Approve(n) => format!("Approved #{n}"),
            Self::RequestChanges(n, _) => format!("Asked for changes on #{n}"),
            Self::Comment(n, _) => format!("Commented on #{n}"),
            Self::Merge { number, .. } => format!("Merged #{number}"),
            Self::Ready(n) => format!("Marked #{n} ready for review"),
            Self::Close(n) => format!("Closed #{n}"),
            Self::CreateWeb => "Opened GitHub to create a pull request".to_owned(),
        }
    }

    /// Whether it changes something on GitHub (and so asks first).
    pub fn needs_confirming(&self) -> bool {
        !matches!(self, Self::Checkout(_) | Self::CreateWeb)
    }
}

/// `gh` arguments doing it.
pub fn action_args(action: &PrAction) -> Vec<String> {
    let n = |n: &u64| n.to_string();
    let words: Vec<String> = match action {
        PrAction::Checkout(num) => vec!["pr".into(), "checkout".into(), n(num)],
        PrAction::Approve(num) => vec!["pr".into(), "review".into(), n(num), "--approve".into()],
        PrAction::RequestChanges(num, body) => vec![
            "pr".into(),
            "review".into(),
            n(num),
            "--request-changes".into(),
            "--body".into(),
            body.clone(),
        ],
        PrAction::Comment(num, body) => vec![
            "pr".into(),
            "comment".into(),
            n(num),
            "--body".into(),
            body.clone(),
        ],
        PrAction::Merge {
            number,
            method,
            delete_branch,
        } => {
            let how = match method {
                MergeMethod::Squash => "--squash",
                MergeMethod::Merge => "--merge",
                MergeMethod::Rebase => "--rebase",
            };
            let mut v = vec!["pr".into(), "merge".into(), n(number), how.into()];
            if *delete_branch {
                v.push("--delete-branch".into());
            }
            v
        }
        PrAction::Ready(num) => vec!["pr".into(), "ready".into(), n(num)],
        PrAction::Close(num) => vec!["pr".into(), "close".into(), n(num)],
        PrAction::CreateWeb => vec!["pr".into(), "create".into(), "--web".into()],
    };
    words
}

/// Seconds since 1970 for an RFC 3339 UTC time (`2026-12-26T12:00:00Z`,
/// fractions allowed); None if it isn't one.
pub fn secs(time: &str) -> Option<u64> {
    let (date, clock) = time.trim_end_matches('Z').split_once('T')?;
    let mut d = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut c = clock.splitn(3, ':');
    let (h, min) = (
        c.next()?.parse::<i64>().ok()?,
        c.next()?.parse::<i64>().ok()?,
    );
    let s = c.next()?.split('.').next()?.parse::<i64>().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) {
        return None;
    }
    // Days from 1970-01-01 (Howard Hinnant's days_from_civil).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + h * 3600 + min * 60 + s).ok()
}

/// How long ago, shortly: "now", "5m", "2h", "3d", "2w", "4mo", "1y".
/// Empty when the time can't be read.
pub fn age(updated_at: &str, now_secs: u64) -> String {
    let Some(then) = secs(updated_at) else {
        return String::new();
    };
    let ago = now_secs.saturating_sub(then);
    let (minute, hour, day) = (60, 3600, 86_400);
    match ago {
        a if a < minute => "now".to_owned(),
        a if a < hour => format!("{}m", a / minute),
        a if a < day => format!("{}h", a / hour),
        a if a < 7 * day => format!("{}d", a / day),
        a if a < 30 * day => format!("{}w", a / (7 * day)),
        a if a < 365 * day => format!("{}mo", a / (30 * day)),
        a => format!("{}y", a / (365 * day)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::MergeMethod;

    const SAMPLE: &str = r#"[
      {"number":1,"title":"Cache lookups","headRefName":"feat/cache","author":{"login":"mo"},
       "isDraft":false,"reviewDecision":"APPROVED","updatedAt":"2026-12-26T10:00:00Z",
       "url":"https://github.com/o/r/pull/1",
       "statusCheckRollup":[{"__typename":"CheckRun","status":"COMPLETED","conclusion":"SUCCESS"},
                            {"__typename":"CheckRun","status":"COMPLETED","conclusion":"SKIPPED"}]},
      {"number":2,"title":"Retry","headRefName":"fix/retry","author":{"login":"me"},
       "isDraft":false,"reviewDecision":"CHANGES_REQUESTED","updatedAt":"2026-12-25T10:00:00Z",
       "url":"https://github.com/o/r/pull/2",
       "statusCheckRollup":[{"__typename":"CheckRun","status":"COMPLETED","conclusion":"FAILURE"},
                            {"__typename":"CheckRun","status":"COMPLETED","conclusion":"SUCCESS"}]},
      {"number":3,"title":"Hourly","headRefName":"feat/hourly","author":{"login":"me"},
       "isDraft":true,"reviewDecision":"REVIEW_REQUIRED","updatedAt":"2026-12-20T10:00:00Z",
       "url":"https://github.com/o/r/pull/3",
       "statusCheckRollup":[{"__typename":"CheckRun","status":"IN_PROGRESS","conclusion":""}]},
      {"number":4,"title":"Bump","headRefName":"dependabot/x","author":{"login":"app/dependabot"},
       "isDraft":false,"reviewDecision":"","updatedAt":"2026-12-19T10:00:00Z",
       "url":"https://github.com/o/r/pull/4","statusCheckRollup":[]}
    ]"#;

    #[test]
    fn parses_rows_checks_and_reviews() {
        let rows = parse(SAMPLE.as_bytes()).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].number, 1);
        assert_eq!(rows[0].title, "Cache lookups");
        assert_eq!(rows[0].branch, "feat/cache");
        assert_eq!(rows[0].author, "mo");
        assert_eq!(rows[0].url, "https://github.com/o/r/pull/1");
        assert_eq!(rows[0].checks, Checks::Passed);
        assert_eq!(rows[0].review, Review::Approved);
        assert_eq!(rows[1].checks, Checks::Failed(1));
        assert_eq!(rows[1].review, Review::ChangesRequested);
        assert_eq!(rows[2].checks, Checks::Running);
        assert_eq!(rows[2].review, Review::Wanted);
        assert!(rows[2].is_draft && !rows[1].is_draft);
        assert_eq!(rows[3].checks, Checks::None);
        assert_eq!(rows[3].review, Review::None);
    }

    #[test]
    fn status_contexts_count_by_their_state() {
        let json = r#"[{"number":9,"title":"t","headRefName":"b","author":{"login":"a"},
          "isDraft":false,"reviewDecision":"","updatedAt":"2026-12-19T10:00:00Z","url":"u",
          "statusCheckRollup":[{"__typename":"StatusContext","state":"ERROR"},
                               {"__typename":"StatusContext","state":"FAILURE"},
                               {"__typename":"StatusContext","state":"PENDING"}]}]"#;
        assert_eq!(parse(json.as_bytes()).unwrap()[0].checks, Checks::Failed(2));
        let pending = json
            .replace("\"ERROR\"", "\"SUCCESS\"")
            .replace("\"FAILURE\"", "\"SUCCESS\"");
        assert_eq!(
            parse(pending.as_bytes()).unwrap()[0].checks,
            Checks::Running
        );
    }

    #[test]
    fn bad_json_is_an_error() {
        assert!(parse(b"nope").is_err());
    }

    fn has_pair(args: &[String], a: &str, b: &str) -> bool {
        args.windows(2).any(|w| w[0] == a && w[1] == b)
    }

    #[test]
    fn tab_arguments() {
        for tab in Tab::ALL {
            let args = list_args(tab);
            assert_eq!(args[..2], ["pr", "list"], "{tab:?}");
            assert!(args.ends_with(&["--json".to_owned(), FIELDS.to_owned()]));
        }
        let review = list_args(Tab::ToReview);
        assert!(has_pair(&review, "--search", "review-requested:@me"));
        assert!(has_pair(&review, "--state", "open"));
        let closed = list_args(Tab::Closed);
        assert!(has_pair(&closed, "--state", "closed"));
        assert!(has_pair(&closed, "--limit", "30"));
        assert!(has_pair(&list_args(Tab::Mine), "--author", "@me"));
        assert!(has_pair(&list_args(Tab::Open), "--state", "open"));
    }

    #[test]
    fn action_arguments() {
        let merge = PrAction::Merge {
            number: 7,
            method: MergeMethod::Rebase,
            delete_branch: true,
        };
        assert_eq!(
            action_args(&merge),
            ["pr", "merge", "7", "--rebase", "--delete-branch"]
        );
        let squash = PrAction::Merge {
            number: 7,
            method: MergeMethod::Squash,
            delete_branch: false,
        };
        assert_eq!(action_args(&squash), ["pr", "merge", "7", "--squash"]);
        assert_eq!(
            action_args(&PrAction::RequestChanges(3, "fix it".into())),
            ["pr", "review", "3", "--request-changes", "--body", "fix it"]
        );
        assert_eq!(
            action_args(&PrAction::Comment(3, "nice".into())),
            ["pr", "comment", "3", "--body", "nice"]
        );
        assert_eq!(
            action_args(&PrAction::Approve(3)),
            ["pr", "review", "3", "--approve"]
        );
        assert_eq!(action_args(&PrAction::Ready(3)), ["pr", "ready", "3"]);
        assert_eq!(action_args(&PrAction::Close(3)), ["pr", "close", "3"]);
        assert_eq!(action_args(&PrAction::Checkout(5)), ["pr", "checkout", "5"]);
        assert_eq!(action_args(&PrAction::CreateWeb), ["pr", "create", "--web"]);
        assert_eq!(PrAction::Approve(3).done(), "Approved #3");
        assert_eq!(merge.done(), "Merged #7");
    }

    #[test]
    fn ages() {
        let now = secs("2026-12-26T12:00:00Z").unwrap();
        assert_eq!(age("2026-12-26T11:59:30Z", now), "now");
        assert_eq!(age("2026-12-26T11:55:00Z", now), "5m");
        assert_eq!(age("2026-12-26T10:00:00Z", now), "2h");
        assert_eq!(age("2026-12-25T12:00:00Z", now), "1d");
        assert_eq!(age("2026-12-12T12:00:00Z", now), "2w");
        assert_eq!(age("2026-09-26T12:00:00Z", now), "3mo");
        assert_eq!(age("2024-12-26T12:00:00Z", now), "2y");
        assert_eq!(age("junk", now), "");
        // The Unix epoch, as a check on the date arithmetic.
        assert_eq!(secs("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(secs("2000-03-01T00:00:00Z"), Some(951_868_800));
    }
}
