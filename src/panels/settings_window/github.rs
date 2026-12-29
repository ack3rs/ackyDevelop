//! Settings › GitHub: the switch and what it covers, then the GitHub CLI
//! card. Whether `gh` is found and signed in is checked on a thread (it may
//! wait on the network) when the page first shows and on Check again.

use std::path::PathBuf;
use std::sync::mpsc;

use egui::{Align, Layout, RichText, Sense, Ui, vec2};

use super::suggestions::{
    LABEL_SIZE, Rows, button, caption, card, help_rich, help_text, text_font, toggle,
};
use crate::settings::Settings;
use crate::theme;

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

/// Settings › GitHub as drawn in the design: the switch with what it covers
/// set in under it (greyed out while it's off), then the GitHub CLI card.
pub(super) fn page(ui: &mut Ui, state: &mut super::SettingsUi, settings: &mut Settings) {
    let g = &mut settings.github;
    ui.set_max_width(ui.available_width().min(900.0));
    card(ui, false, |ui| {
        let mut rows = Rows::new(&mut state.highlight);
        rows.row(
            ui,
            "GitHub integration",
            help_rich(
                "Pull requests and issues from GitHub, read with the GitHub CLI (gh). \
                 Nothing is asked when this is off",
            ),
            40.0,
            |ui| {
                toggle(ui, &mut g.enabled, "GitHub integration");
            },
        );
        let on = g.enabled;
        rows.indent(SUB_INDENT);
        ui.add_enabled_ui(on, |ui| {
            rows.row(
                ui,
                "Badges on the Welcome screen",
                help_rich("Open pull requests and issues next to each project"),
                40.0,
                |ui| {
                    toggle(ui, &mut g.welcome_badges, "Badges on the Welcome screen");
                },
            );
            rows.row(
                ui,
                "Pull Requests panel",
                help_rich("An icon in the left strip of an open project"),
                40.0,
                |ui| {
                    toggle(ui, &mut g.panel, "Pull Requests panel");
                },
            );
            rows.row(
                ui,
                "Counts in the status bar",
                help_rich("Open pull requests and issues at the bottom of an open project"),
                40.0,
                |ui| {
                    toggle(ui, &mut g.status_bar, "Counts in the status bar");
                },
            );
            let minutes = &mut g.refresh_minutes;
            rows.row(
                ui,
                "Check for changes every",
                help_rich("The Pull Requests panel while it shows, and the status bar's counts"),
                140.0,
                |ui| {
                    egui::ComboBox::from_id_salt("github_refresh")
                        .width(120.0)
                        .selected_text(every(*minutes))
                        .show_ui(ui, |ui| {
                            for m in [1, 2, 5, 15] {
                                ui.selectable_value(minutes, m, every(m));
                            }
                        });
                },
            );
        });
    });
    cli_card(ui, &mut state.gh);
}

/// How far the settings under the switch are set in.
pub(super) const SUB_INDENT: f32 = 22.0;

/// "1 minute", "5 minutes".
pub(super) fn every(minutes: u32) -> String {
    if minutes == 1 {
        "1 minute".to_owned()
    } else {
        format!("{minutes} minutes")
    }
}

/// The GitHub CLI card: a dot and what was found, gh's path and that no
/// tokens are kept under it, and Check again on the right.
fn cli_card(ui: &mut Ui, check: &mut CliCheck) {
    check.poll();
    // Tests never run the real gh (it may ask the network).
    if cfg!(not(test)) && check.status.is_none() && check.running.is_none() {
        check.start(ui.ctx());
    }
    let c = theme::c();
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
    let help = match check.status.as_ref().and_then(|s| s.path.as_ref()) {
        Some(path) => format!("{} — {NO_TOKENS}", path.display()),
        None => NO_TOKENS.to_owned(),
    };
    caption(ui, "GITHUB CLI");
    card(ui, false, |ui| {
        ui.add_space(12.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let words = (ui.available_width() - 140.0).max(140.0);
            let left = ui
                .allocate_ui_with_layout(vec2(words, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(words);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        ui.painter().circle_filled(dot.center(), 4.0, colour);
                        ui.add(
                            egui::Label::new(
                                RichText::new(line)
                                    .font(text_font(LABEL_SIZE))
                                    .color(c.text),
                            )
                            .selectable(false),
                        );
                    });
                    help_text(ui, help_rich(&help));
                })
                .response
                .rect;
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), left.height()),
                Layout::right_to_left(Align::Center),
                |ui| {
                    ui.set_min_height(left.height());
                    ui.add_enabled_ui(check.running.is_none(), |ui| {
                        if button(ui, "Check again").clicked() {
                            check.start(ui.ctx());
                        }
                    });
                },
            );
        });
        ui.add_space(12.0);
    });
}

const NO_TOKENS: &str = "ackyDevelop keeps no tokens of its own";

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
