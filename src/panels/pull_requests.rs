//! The Pull Requests panel: a project's pull requests from GitHub, one row
//! each, to act on or open on GitHub. Everything goes through `gh` on a
//! worker thread; the panel never waits on the network. It loads when first
//! shown, on a tab, on ⟳, after an action, and every few minutes while it
//! shows. Anything that changes something on GitHub asks first ([`Confirm`]).

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use egui::{Align, Layout, RichText, Sense, Ui};
use egui_phosphor::regular as icon;

use super::side_panel;
use crate::github::pulls::{self, Checks, PrAction, PullRequest, Review, Tab};
use crate::settings::MergeMethod;
use crate::theme;
use crate::widgets;

/// Why there's no list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    NotGitHub,
    NoGh,
    SignedOut,
    /// gh's own words.
    Failed(String),
}

impl Problem {
    fn text(&self) -> String {
        match self {
            Self::NotGitHub => "This project isn't on GitHub".to_owned(),
            Self::NoGh => "Install the GitHub CLI (gh) to see pull requests".to_owned(),
            Self::SignedOut => "Sign in with `gh auth login` to see pull requests".to_owned(),
            Self::Failed(why) => why.clone(),
        }
    }
}

/// What the panel asks the workspace to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelAction {
    /// Open this page in the browser.
    Open(String),
    /// Copy this link.
    Copy(String),
    /// Compare the current branch with pull request N's head, fetched as
    /// `refs/remotes/origin/pr/N`.
    Compare(u64),
    /// Run this (no confirming needed): save files first for a checkout.
    Run(PrAction),
}

/// One load's answer.
struct Loaded {
    tab: Tab,
    rows: Result<Vec<PullRequest>, Problem>,
    to_review: Option<usize>,
    login: Option<String>,
    repo: Option<String>,
}

/// A job's answer: an action's, or a Compare's fetch.
enum Job {
    Action(PrAction),
    Fetch(u64),
}

pub struct PullRequests {
    root: PathBuf,
    tab: Tab,
    rows: Result<Vec<PullRequest>, Problem>,
    /// Loaded at least once (for the current tab).
    loaded: bool,
    to_review: Option<usize>,
    login: Option<String>,
    repo: Option<String>,
    loaded_at: Option<Instant>,
    loading: Option<Receiver<Loaded>>,
    job: Option<(Job, Receiver<Result<String, String>>)>,
    outcome: Option<(PrAction, Result<String, String>)>,
    compare: Option<u64>,
    selected: Option<u64>,
    /// The question asked before something changes on GitHub.
    pub confirm: Option<Confirm>,
    /// The merge last chosen, for settings to keep.
    merge_choice: Option<MergeMethod>,
}

impl PullRequests {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            tab: Tab::Open,
            rows: Ok(Vec::new()),
            loaded: false,
            to_review: None,
            login: None,
            repo: None,
            loaded_at: None,
            loading: None,
            job: None,
            outcome: None,
            compare: None,
            selected: None,
            confirm: None,
            merge_choice: None,
        }
    }

    /// Ask again (unless asking already).
    pub fn load(&mut self, ctx: &egui::Context) {
        if self.loading.is_some() {
            return;
        }
        let (send, recv) = mpsc::channel();
        let (root, tab, login, repo) = (
            self.root.clone(),
            self.tab,
            self.login.clone(),
            self.repo.clone(),
        );
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(fetch(&root, tab, login, repo));
            ctx.request_repaint();
        });
        self.loading = Some(recv);
    }

    /// Forget whatever is in flight (the integration was switched off, or
    /// the panel closed): no answer will be shown.
    pub fn cancel(&mut self) {
        self.loading = None;
        self.loaded = false;
    }

    /// Run an action on the worker; its outcome comes back from
    /// [`PullRequests::take_outcome`].
    pub fn run(&mut self, action: PrAction, ctx: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        let args = pulls::action_args(&action);
        self.job = Some((
            Job::Action(action),
            self.spawn(ctx, move |root| {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                crate::github::gh(root, &args, crate::github::ACTION_TIMEOUT)
                    .map(|out| String::from_utf8_lossy(&out).trim().to_owned())
            }),
        ));
    }

    /// Fetch pull request N's head, then ask for a Compare.
    fn fetch_for_compare(&mut self, number: u64, ctx: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        let refspec = format!("+refs/pull/{number}/head:refs/remotes/origin/pr/{number}");
        self.job = Some((
            Job::Fetch(number),
            self.spawn(ctx, move |root| {
                crate::git::git(root, &["fetch", "--quiet", "origin", &refspec])
                    .map(|_| String::new())
            }),
        ));
    }

    fn spawn(
        &self,
        ctx: &egui::Context,
        work: impl FnOnce(&std::path::Path) -> Result<String, String> + Send + 'static,
    ) -> Receiver<Result<String, String>> {
        let (send, recv) = mpsc::channel();
        let root = self.root.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(work(&root));
            ctx.request_repaint();
        });
        recv
    }

    /// An action's outcome, once.
    pub fn take_outcome(&mut self) -> Option<(PrAction, Result<String, String>)> {
        self.outcome.take()
    }

    /// The merge chosen in the last Merge dialog, once.
    pub fn take_merge_choice(&mut self) -> Option<MergeMethod> {
        self.merge_choice.take()
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.loading
            && let Ok(done) = rx.try_recv()
        {
            self.loading = None;
            if done.tab == self.tab {
                self.rows = done.rows;
                self.loaded = true;
                self.loaded_at = Some(Instant::now());
            }
            if done.to_review.is_some() {
                self.to_review = done.to_review;
            }
            self.login = done.login.or(self.login.take());
            self.repo = done.repo.or(self.repo.take());
        }
        if let Some((_, rx)) = &self.job
            && let Ok(result) = rx.try_recv()
            && let Some((job, _)) = self.job.take()
        {
            match job {
                Job::Action(action) => {
                    self.outcome = Some((action, result));
                    self.load(ctx);
                }
                Job::Fetch(n) => match result {
                    Ok(_) => self.compare = Some(n),
                    Err(e) => {
                        self.outcome = Some((
                            PrAction::Checkout(n),
                            Err(format!("Couldn't fetch #{n} to compare:\n{e}")),
                        ));
                    }
                },
            }
        }
    }

    /// Draw the panel. `refresh` is how often to ask again while showing.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        refresh: Duration,
        merge: MergeMethod,
    ) -> Option<PanelAction> {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        let due = self.loaded_at.is_none_or(|at| at.elapsed() >= refresh);
        if !self.loaded || due {
            self.load(&ctx);
        }
        if let Some(at) = self.loaded_at {
            ctx.request_repaint_after(
                refresh
                    .saturating_sub(at.elapsed())
                    .max(Duration::from_secs(1)),
            );
        }
        if let Some(n) = self.compare.take() {
            return Some(PanelAction::Compare(n));
        }
        let mut action = None;
        self.header(ui, &ctx, &mut action);
        self.tabs(ui, &ctx);
        match &self.rows {
            _ if !self.loaded => {
                side_panel::empty(ui, "Loading…");
            }
            Err(problem) => side_panel::empty(ui, &problem.text()),
            Ok(rows) if rows.is_empty() => side_panel::empty(ui, self.tab.empty()),
            Ok(_) => self.list(ui, &ctx, merge, &mut action),
        }
        action
    }

    fn header(&mut self, ui: &mut Ui, ctx: &egui::Context, action: &mut Option<PanelAction>) {
        let open = match (&self.rows, self.tab) {
            (Ok(rows), Tab::Open) if self.loaded && !rows.is_empty() => Some(rows.len()),
            _ => None,
        };
        let busy = self.loading.is_some() || self.job.is_some();
        let repo_url = self
            .repo
            .as_ref()
            .map(|r| format!("https://github.com/{r}/pulls"));
        side_panel::header(ui, |ui| {
            ui.label(theme::panel_title("Pull Requests"));
            if let Some(n) = open {
                ui.label(
                    RichText::new(format!("{n} open"))
                        .small()
                        .color(theme::c().green),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, icon::ARROWS_CLOCKWISE, false, "Refresh").clicked() {
                    self.load(ctx);
                }
                if let Some(url) = &repo_url
                    && widgets::icon_button(ui, icon::ARROW_SQUARE_OUT, false, "Open on GitHub")
                        .clicked()
                {
                    *action = Some(PanelAction::Open(url.clone()));
                }
                if self.repo.is_some()
                    && widgets::icon_button(ui, icon::PLUS, false, "New pull request on GitHub")
                        .clicked()
                {
                    *action = Some(PanelAction::Run(PrAction::CreateWeb));
                }
                if busy {
                    ui.add(egui::Spinner::new().size(12.0));
                }
            });
        });
    }

    fn tabs(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            for tab in Tab::ALL {
                let label = match (tab, self.to_review) {
                    (Tab::ToReview, Some(n)) if n > 0 => format!("{} {n}", tab.label()),
                    _ => tab.label().to_owned(),
                };
                if widgets::pill(ui, &label, self.tab == tab).clicked() && self.tab != tab {
                    self.tab = tab;
                    self.loaded = false;
                    self.loading = None;
                    self.selected = None;
                    self.load(ctx);
                }
            }
        });
        ui.separator();
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        merge: MergeMethod,
        action: &mut Option<PanelAction>,
    ) {
        let Ok(rows) = &self.rows else { return };
        let rows = rows.clone();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let footer = 34.0;
        egui::ScrollArea::vertical()
            .id_salt("pull_requests")
            .auto_shrink(false)
            .max_height((ui.available_height() - footer).max(40.0))
            .show(ui, |ui| {
                for pr in &rows {
                    self.row(ui, ctx, pr, now, merge, action);
                }
            });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(widgets::dim(self.repo.clone().unwrap_or_default()).small());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(at) = self.loaded_at {
                    let secs = at.elapsed().as_secs();
                    let ago = if secs < 60 {
                        format!("{secs}s")
                    } else {
                        format!("{}m", secs / 60)
                    };
                    ui.label(widgets::dim(format!("Updated {ago} ago")).small());
                }
            });
        });
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pr: &PullRequest,
        now: u64,
        merge: MergeMethod,
        action: &mut Option<PanelAction>,
    ) {
        let c = theme::c();
        let selected = self.selected == Some(pr.number);
        let frame = egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(6, 5))
            .corner_radius(4)
            .fill(if selected {
                c.accent_fill
            } else {
                egui::Color32::TRANSPARENT
            });
        let inner = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(widgets::dim(format!("#{}", pr.number)).small());
                let menu = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let more = widgets::icon_button(ui, icon::DOTS_THREE_VERTICAL, false, "More");
                    // What's left goes to the title, read from the left
                    // after the number, with "draft" just after it.
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        if pr.is_draft {
                            let draft = ui.painter().layout_no_wrap(
                                "draft".to_owned(),
                                egui::TextStyle::Small.resolve(ui.style()),
                                c.text_dim,
                            );
                            let room = draft.size().x + ui.spacing().item_spacing.x;
                            ui.scope(|ui| {
                                ui.set_max_width((ui.available_width() - room).max(0.0));
                                ui.add(egui::Label::new(pr.title.as_str()).truncate());
                            });
                            ui.label(widgets::dim("draft").small());
                        } else {
                            ui.add(egui::Label::new(pr.title.as_str()).truncate());
                        }
                    });
                    more
                });
                let more = menu.inner;
                egui::Popup::menu(&more).show(|ui| self.menu(ui, ctx, pr, merge, action));
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                // The age at the far right; the rest reads from the left.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(widgets::dim(pulls::age(&pr.updated_at, now)).small());
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(widgets::dim(&pr.branch).small().monospace())
                                .truncate(),
                        );
                        let me = self.login.as_deref() == Some(pr.author.as_str());
                        ui.label(widgets::dim(if me { "you" } else { &pr.author }).small());
                        let (glyph, checks, colour) = match pr.checks {
                            Checks::None => (icon::MINUS, "no checks".to_owned(), c.text_dim),
                            Checks::Running => {
                                (icon::CIRCLE_NOTCH, "checks running".to_owned(), c.yellow)
                            }
                            Checks::Passed => (icon::CHECK, "checks".to_owned(), c.green),
                            Checks::Failed(n) => (icon::X, format!("{n} failed"), c.red),
                        };
                        status(ui, glyph, &checks, colour);
                        let review = match pr.review {
                            Review::None => None,
                            Review::Wanted => Some((icon::DOT_OUTLINE, "review wanted", c.yellow)),
                            Review::Approved => Some((icon::CHECK, "approved", c.green)),
                            Review::ChangesRequested => Some((icon::X, "changes requested", c.red)),
                        };
                        if let Some((glyph, text, colour)) = review {
                            status(ui, glyph, text, colour);
                        }
                    });
                });
            });
            if selected {
                ui.horizontal(|ui| {
                    if ui.button("Check out").clicked() {
                        *action = Some(PanelAction::Run(PrAction::Checkout(pr.number)));
                    }
                    if ui.button("GitHub").clicked() {
                        *action = Some(PanelAction::Open(pr.url.clone()));
                    }
                });
            }
        });
        let response = ui.interact(
            inner.response.rect,
            ui.scope_id().with(("pr_row", pr.number)),
            Sense::click(),
        );
        // Screen readers (and the UI tests) see the row as its title.
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, selected, &pr.title)
        });
        if response.double_clicked() {
            *action = Some(PanelAction::Open(pr.url.clone()));
        } else if response.clicked() {
            self.selected = Some(pr.number);
        }
        if selected
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
            && ui.memory(|m| m.focused().is_none())
        {
            *action = Some(PanelAction::Open(pr.url.clone()));
        }
        response.context_menu(|ui| self.menu(ui, ctx, pr, merge, action));
    }

    fn menu(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pr: &PullRequest,
        merge: MergeMethod,
        action: &mut Option<PanelAction>,
    ) {
        let ask = |s: &mut Self, kind: Kind| {
            s.confirm = Some(Confirm::new(kind, pr.number, pr.title.clone(), merge));
        };
        if ui.button("Open on GitHub").clicked() {
            *action = Some(PanelAction::Open(pr.url.clone()));
        }
        if ui.button("Copy link").clicked() {
            *action = Some(PanelAction::Copy(pr.url.clone()));
        }
        ui.separator();
        if ui.button("Check out branch").clicked() {
            *action = Some(PanelAction::Run(PrAction::Checkout(pr.number)));
        }
        if ui.button("Compare with current branch").clicked() {
            self.fetch_for_compare(pr.number, ctx);
        }
        ui.separator();
        if ui.button("Approve").clicked() {
            ask(self, Kind::Approve);
        }
        if ui.button("Request changes…").clicked() {
            ask(self, Kind::RequestChanges);
        }
        if ui.button("Comment…").clicked() {
            ask(self, Kind::Comment);
        }
        ui.separator();
        if ui.button("Merge…").clicked() {
            ask(self, Kind::Merge);
        }
        if pr.is_draft && ui.button("Mark ready for review").clicked() {
            ask(self, Kind::Ready);
        }
        if ui
            .button(RichText::new("Close…").color(theme::c().red))
            .clicked()
        {
            ask(self, Kind::Close);
        }
    }

    /// Draw the confirming dialog, if one is open. Returns the action to
    /// run once confirmed.
    pub fn dialog(&mut self, ctx: &egui::Context) -> Option<PrAction> {
        let confirm = self.confirm.as_mut()?;
        let mut go = None;
        let mut close = false;
        super::dialog::show(ctx, "pull_request_confirm", 480.0, |ui| {
            use super::dialog::{self, Button, Tone};
            let tone = if confirm.kind == Kind::Close {
                Tone::Danger
            } else {
                Tone::Ask
            };
            dialog::header(ui, icon::GIT_PULL_REQUEST, tone, confirm.title());
            match confirm.kind {
                Kind::RequestChanges | Kind::Comment => {
                    ui.add(
                        egui::TextEdit::multiline(&mut confirm.text)
                            .hint_text(if confirm.kind == Kind::Comment {
                                "Your comment"
                            } else {
                                "What needs changing"
                            })
                            .desired_rows(4)
                            .desired_width(f32::INFINITY),
                    );
                }
                Kind::Merge => {
                    ui.horizontal(|ui| {
                        for (method, label) in [
                            (MergeMethod::Squash, "Squash"),
                            (MergeMethod::Merge, "Merge commit"),
                            (MergeMethod::Rebase, "Rebase"),
                        ] {
                            ui.radio_value(&mut confirm.method, method, label);
                        }
                    });
                    widgets::checkbox(
                        ui,
                        egui::Checkbox::new(&mut confirm.delete_branch, "Delete the branch"),
                    );
                }
                Kind::Close => dialog::text(ui, "It can be reopened on GitHub."),
                Kind::Approve | Kind::Ready => {}
            }
            dialog::footer(ui, |ui| {
                let kind = if confirm.kind == Kind::Close {
                    Button::Danger
                } else {
                    Button::Main
                };
                if dialog::button(ui, confirm.kind.verb(), kind, confirm.can_confirm()).clicked() {
                    go = Some(confirm.action());
                }
                if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                    close = true;
                }
            });
        });
        if let Some(PrAction::Merge { method, .. }) = &go {
            self.merge_choice = Some(*method);
        }
        if go.is_some() || close {
            self.confirm = None;
        }
        go
    }
}

/// An icon (in the icon font: the panel's font has no such glyphs) and a
/// few words, both in `colour`.
fn status(ui: &mut Ui, glyph: &str, text: &str, colour: egui::Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.label(
            RichText::new(glyph)
                .font(theme::panel_icons(-2.0))
                .color(colour),
        );
        ui.label(RichText::new(text).small().color(colour));
    });
}

/// Load a tab: the rows, the To review count alongside Open, and (once)
/// who's signed in and the repository's name.
fn fetch(root: &std::path::Path, tab: Tab, login: Option<String>, repo: Option<String>) -> Loaded {
    let fail = |problem| Loaded {
        tab,
        rows: Err(problem),
        to_review: None,
        login: None,
        repo: None,
    };
    if !crate::github::is_github_repo(root) {
        return fail(Problem::NotGitHub);
    }
    if crate::github::gh_binary().is_none() {
        return fail(Problem::NoGh);
    }
    let list = |tab| {
        let args = pulls::list_args(tab);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        crate::github::gh(root, &args, crate::github::GH_TIMEOUT)
    };
    let rows = match list(tab) {
        Ok(out) => pulls::parse(&out).map_err(Problem::Failed),
        Err(why) => {
            let signed_in = crate::github::run_gh(root, &["auth", "status", "--active"])
                .is_some_and(|(ok, _)| ok);
            return fail(if signed_in {
                Problem::Failed(why)
            } else {
                Problem::SignedOut
            });
        }
    };
    let to_review = match tab {
        Tab::ToReview => rows.as_ref().ok().map(Vec::len),
        Tab::Open => list(Tab::ToReview)
            .ok()
            .and_then(|out| pulls::parse(&out).ok())
            .map(|r| r.len()),
        _ => None,
    };
    let text = |args: &[&str]| {
        crate::github::gh(root, args, crate::github::GH_TIMEOUT)
            .ok()
            .map(|out| String::from_utf8_lossy(&out).trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    let login = login.or_else(|| text(&["api", "user", "--jq", ".login"]));
    let repo = repo.or_else(|| {
        text(&[
            "repo",
            "view",
            "--json",
            "nameWithOwner",
            "--jq",
            ".nameWithOwner",
        ])
    });
    Loaded {
        tab,
        rows,
        to_review,
        login,
        repo,
    }
}

/// What a confirming dialog asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Approve,
    RequestChanges,
    Comment,
    Merge,
    Ready,
    Close,
}

impl Kind {
    fn verb(self) -> &'static str {
        match self {
            Self::Approve => "Approve",
            Self::RequestChanges => "Request Changes",
            Self::Comment => "Comment",
            Self::Merge => "Merge",
            Self::Ready => "Mark Ready",
            Self::Close => "Close",
        }
    }
}

/// The question before something changes on GitHub, and its answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    pub kind: Kind,
    pub number: u64,
    pub title: String,
    /// What's typed, for Request changes and Comment.
    pub text: String,
    pub method: MergeMethod,
    pub delete_branch: bool,
}

impl Confirm {
    pub fn new(kind: Kind, number: u64, title: String, method: MergeMethod) -> Self {
        Self {
            kind,
            number,
            title,
            text: String::new(),
            method,
            delete_branch: true,
        }
    }

    /// The dialog's question.
    pub fn title(&self) -> String {
        let what = match self.kind {
            Kind::Approve => "Approve",
            Kind::RequestChanges => "Request changes on",
            Kind::Comment => "Comment on",
            Kind::Merge => "Merge",
            Kind::Ready => "Mark ready for review:",
            Kind::Close => "Close",
        };
        format!("{what} #{} {}?", self.number, self.title)
    }

    /// Request changes and Comment need something said.
    pub fn can_confirm(&self) -> bool {
        !matches!(self.kind, Kind::RequestChanges | Kind::Comment) || !self.text.trim().is_empty()
    }

    pub fn action(&self) -> PrAction {
        let n = self.number;
        match self.kind {
            Kind::Approve => PrAction::Approve(n),
            Kind::RequestChanges => PrAction::RequestChanges(n, self.text.trim().to_owned()),
            Kind::Comment => PrAction::Comment(n, self.text.trim().to_owned()),
            Kind::Merge => PrAction::Merge {
                number: n,
                method: self.method,
                delete_branch: self.delete_branch,
            },
            Kind::Ready => PrAction::Ready(n),
            Kind::Close => PrAction::Close(n),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::pulls::PrAction;

    fn confirm(kind: Kind, text: &str) -> Confirm {
        let mut c = Confirm::new(kind, 3, "Retry on 503".into(), MergeMethod::Squash);
        c.text = text.into();
        c
    }

    #[test]
    fn confirm_needs_text() {
        assert!(!confirm(Kind::RequestChanges, "").can_confirm());
        assert!(!confirm(Kind::Comment, "  \n ").can_confirm());
        assert!(confirm(Kind::Comment, "Looks good").can_confirm());
        assert!(confirm(Kind::Approve, "").can_confirm());
        assert_eq!(
            confirm(Kind::Comment, " Looks good ").action(),
            PrAction::Comment(3, "Looks good".into())
        );
        let mut merge = confirm(Kind::Merge, "");
        merge.method = MergeMethod::Rebase;
        assert_eq!(
            merge.action(),
            PrAction::Merge {
                number: 3,
                method: MergeMethod::Rebase,
                delete_branch: true
            }
        );
        assert_eq!(confirm(Kind::Close, "").title(), "Close #3 Retry on 503?");
    }
}
