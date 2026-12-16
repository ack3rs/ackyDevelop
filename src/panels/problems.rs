//! The Errors list (#13, #48): gopls diagnostics for the whole project and
//! the YAML checker's findings, grouped by file,
//! errors first. Clicking one opens the file there.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use egui_phosphor::regular as icon;

use super::side_panel::{empty, header};
use crate::lsp::{Diagnostic, Severity};
use crate::{theme, widgets};

/// gopls' state, as the panel shows it.
pub enum Status<'a> {
    /// Running: diagnostics by file.
    Running(&'a HashMap<PathBuf, Vec<Diagnostic>>),
    /// Off in Settings.
    Off,
    /// Not started yet (no Go file opened).
    Idle,
    /// Why it isn't running.
    Failed(&'a str),
}

/// (errors, warnings) across the project.
pub fn counts(all: &HashMap<PathBuf, Vec<Diagnostic>>) -> (usize, usize) {
    all.values()
        .flatten()
        .fold((0, 0), |(e, w), d| match d.severity {
            Severity::Error => (e + 1, w),
            Severity::Warning => (e, w + 1),
            Severity::Info => (e, w),
        })
}

/// Files with problems, those with errors first, then by path.
fn sorted<'a>(
    maps: &[&'a HashMap<PathBuf, Vec<Diagnostic>>],
) -> Vec<(&'a PathBuf, Vec<&'a Diagnostic>)> {
    let mut files: Vec<(&PathBuf, Vec<&Diagnostic>)> = maps
        .iter()
        .flat_map(|m| m.iter())
        .map(|(p, ds)| {
            let mut ds: Vec<&Diagnostic> = ds.iter().collect();
            ds.sort_by_key(|d| (d.severity, d.start));
            (p, ds)
        })
        .filter(|(_, ds)| !ds.is_empty())
        .collect();
    files.sort_by_key(|(p, ds)| (ds[0].severity, (*p).clone()));
    files
}

/// A diagnostic clicked: its file, 0-based line and UTF-16 column, and
/// whether it was its Fix button.
pub struct Picked {
    pub path: PathBuf,
    pub line: usize,
    pub column: usize,
    pub fix: bool,
}

/// Draw the panel. Returns a diagnostic picked.
pub fn show(
    ui: &mut Ui,
    status: Status,
    yaml: &HashMap<PathBuf, Vec<Diagnostic>>,
    root: &Path,
) -> Option<Picked> {
    let c = theme::c();
    let mut picked = None;
    let go = match &status {
        Status::Running(all) => Some(*all),
        _ => None,
    };
    let (go_errors, go_warnings) = go.map_or((0, 0), counts);
    let (yaml_errors, yaml_warnings) = counts(yaml);
    let any_yaml = yaml.values().any(|d| !d.is_empty());
    header(ui, |ui| {
        // The bottom strip's tab says "Errors" (#49).
        if go.is_some() || any_yaml {
            let (errors, warnings) = (go_errors + yaml_errors, go_warnings + yaml_warnings);
            ui.label(
                RichText::new(format!("{} {errors}", icon::X_CIRCLE)).color(if errors > 0 {
                    c.red
                } else {
                    c.text_dim
                }),
            );
            ui.label(
                RichText::new(format!("{} {warnings}", icon::WARNING)).color(if warnings > 0 {
                    c.orange
                } else {
                    c.text_dim
                }),
            );
            let from = match (go.is_some(), any_yaml) {
                (true, true) => "from gopls and YAML",
                (true, false) => "from gopls",
                _ => "from YAML",
            };
            ui.label(widgets::dim(from));
        }
    });
    let empty_go = HashMap::new();
    // gopls' messages when it isn't running only matter if there's
    // nothing else to show.
    let all = match status {
        Status::Running(all) => all,
        _ if any_yaml => &empty_go,
        Status::Off => {
            empty(
                ui,
                "Go diagnostics are off (Settings › Languages › Use gopls).",
            );
            return None;
        }
        Status::Idle => {
            empty(ui, "Open a Go file to check the project with gopls.");
            return None;
        }
        Status::Failed(why) => {
            empty(ui, why);
            return None;
        }
    };
    if all.values().all(Vec::is_empty) && !any_yaml {
        empty(ui, "No errors found");
        return None;
    }
    egui::ScrollArea::vertical()
        .id_salt("problems_list")
        .auto_shrink(false)
        .show(ui, |ui| {
            for (path, diagnostics) in sorted(&[all, yaml]) {
                let rel = path.strip_prefix(root).unwrap_or(path);
                let name = rel
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    crate::file_icons::paint(
                        ui.painter(),
                        rect.center(),
                        13.0,
                        crate::file_icons::for_file(&name),
                    );
                    ui.label(RichText::new(&name).strong());
                    let dir = rel
                        .parent()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    ui.label(widgets::dim(dir));
                    ui.label(widgets::dim(diagnostics.len().to_string()));
                });
                for d in diagnostics {
                    let (glyph, colour) = match d.severity {
                        Severity::Error => (icon::X_CIRCLE, c.red),
                        Severity::Warning => (icon::WARNING, c.orange),
                        Severity::Info => (icon::INFO, c.text_dim),
                    };
                    let mut lines = d.message.lines();
                    let first_line = lines.next().unwrap_or_default();
                    // A second line is how to fix it (YAML).
                    let fix = lines.next();
                    let mut job = egui::text::LayoutJob::default();
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    job.append(
                        &format!("{glyph}  "),
                        12.0,
                        egui::TextFormat::simple(font.clone(), colour),
                    );
                    job.append(
                        first_line,
                        0.0,
                        egui::TextFormat::simple(font.clone(), c.text),
                    );
                    job.append(
                        &format!("   :{}:{}", d.start.0 + 1, d.start.1 + 1),
                        0.0,
                        egui::TextFormat::simple(font.clone(), c.text_dim),
                    );
                    if let Some(fix) = fix {
                        // Under the message, past the icon.
                        job.append(
                            &format!("\n     {fix}"),
                            0.0,
                            egui::TextFormat::simple(font, c.text_dim),
                        );
                    }
                    let mut pick = |fix| {
                        picked = Some(Picked {
                            path: path.clone(),
                            line: d.start.0,
                            column: d.start.1,
                            fix,
                        });
                    };
                    let row = |ui: &mut Ui, job: egui::text::LayoutJob| {
                        ui.add(
                            egui::Button::new(job)
                                .frame_when_inactive(false)
                                .min_size(egui::vec2(ui.available_width(), 0.0)),
                        )
                        .on_hover_text(&d.message)
                        .clicked()
                    };
                    if !d.fixable {
                        if row(ui, job) {
                            pick(false);
                        }
                        continue;
                    }
                    // Fix on the right, so the messages line up.
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(format!("{} Fix…", icon::WRENCH))
                                .on_hover_text("See the change before it's made")
                                .clicked()
                            {
                                pick(true);
                            }
                            ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                                if row(ui, job) {
                                    pick(false);
                                }
                            });
                        });
                    });
                }
            }
        });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diag(severity: Severity, line: usize) -> Diagnostic {
        Diagnostic {
            severity,
            message: "m".into(),
            start: (line, 0),
            end: (line, 1),
            source: None,
            fixable: false,
        }
    }

    #[test]
    fn files_with_errors_come_first_and_counts_add_up() {
        let mut all = HashMap::new();
        all.insert(PathBuf::from("/p/a.go"), vec![diag(Severity::Warning, 3)]);
        all.insert(
            PathBuf::from("/p/b.go"),
            vec![diag(Severity::Warning, 9), diag(Severity::Error, 5)],
        );
        assert_eq!(counts(&all), (1, 2));
        let files = sorted(&[&all]);
        assert_eq!(files[0].0, Path::new("/p/b.go"));
        assert_eq!(
            files[0].1[0].severity,
            Severity::Error,
            "errors first in a file"
        );
    }
}
