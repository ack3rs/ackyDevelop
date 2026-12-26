//! Settings › GitHub: the GitHub CLI box under the switch. Whether `gh` is
//! found and signed in, checked on a thread (it may wait on the network)
//! when the page first shows and on Check again.

use std::path::PathBuf;
use std::sync::mpsc;

use egui::{RichText, Ui};

use crate::theme;
use crate::widgets;

/// What the last check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliStatus {
    /// Where gh is; None when it isn't installed.
    pub path: Option<PathBuf>,
    /// "2.63.0", from `gh --version`.
    pub version: Option<String>,
    /// `gh auth status --active` succeeded.
    pub signed_in: bool,
}

#[derive(Default)]
pub struct CliCheck {
    status: Option<CliStatus>,
    running: Option<mpsc::Receiver<CliStatus>>,
}

impl CliCheck {
    /// Check now, unless a check is going.
    pub fn start(&mut self, ctx: &egui::Context) {
        if self.running.is_some() {
            return;
        }
        let (send, recv) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(check());
            ctx.request_repaint();
        });
        self.running = Some(recv);
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.running
            && let Ok(status) = rx.try_recv()
        {
            self.status = Some(status);
            self.running = None;
        }
    }
}

fn check() -> CliStatus {
    let Some(path) = crate::github::gh_binary() else {
        return CliStatus {
            path: None,
            version: None,
            signed_in: false,
        };
    };
    let here = std::env::temp_dir();
    let version = crate::github::run_gh(&here, &["--version"])
        .filter(|(ok, _)| *ok)
        .and_then(|(_, out)| version_of(&String::from_utf8_lossy(&out)));
    let signed_in =
        crate::github::run_gh(&here, &["auth", "status", "--active"]).is_some_and(|(ok, _)| ok);
    CliStatus {
        path: Some(path),
        version,
        signed_in,
    }
}

/// "gh version 2.63.0 (2024-11-27)" gives "2.63.0".
pub fn version_of(text: &str) -> Option<String> {
    text.lines()
        .next()?
        .strip_prefix("gh version ")?
        .split_whitespace()
        .next()
        .map(str::to_owned)
}

/// The box: a dot and what was found, gh's path, and Check again.
pub fn cli_box(ui: &mut Ui, check: &mut CliCheck) {
    check.poll();
    // Tests never run the real gh (it may ask the network).
    if cfg!(not(test)) && check.status.is_none() && check.running.is_none() {
        check.start(ui.ctx());
    }
    let c = theme::c();
    super::indented(ui, |ui| {
        widgets::section(ui, "GitHub CLI");
        ui.horizontal(|ui| {
            let (colour, line) = match &check.status {
                None => (c.text_dim, "Checking…".to_owned()),
                Some(CliStatus { path: None, .. }) => (
                    c.red,
                    "gh not found: install the GitHub CLI to use GitHub here".to_owned(),
                ),
                Some(s) => {
                    let v = s.version.as_deref().unwrap_or("?");
                    if s.signed_in {
                        (c.green, format!("gh {v} · signed in"))
                    } else {
                        (
                            c.orange,
                            format!("gh {v} · not signed in: run gh auth login"),
                        )
                    }
                }
            };
            ui.label(RichText::new("●").color(colour));
            ui.label(line);
            if ui
                .add_enabled(check.running.is_none(), egui::Button::new("Check again"))
                .clicked()
            {
                check.start(ui.ctx());
            }
        });
        if let Some(path) = check.status.as_ref().and_then(|s| s.path.as_ref()) {
            ui.label(widgets::dim(path.display().to_string()));
        }
        ui.label(widgets::dim("ackyDevelop keeps no tokens of its own"));
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_gh_version() {
        assert_eq!(
            super::version_of("gh version 2.63.0 (2024-11-27)\nhttps://github.com/cli/cli\n"),
            Some("2.63.0".to_owned())
        );
        assert_eq!(super::version_of("nope"), None);
    }
}
