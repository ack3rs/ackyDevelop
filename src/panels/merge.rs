//! The conflict resolver (#17): theirs | result | yours, one conflict at a
//! time down the file, with the text both sides agree on in between.
//!
//! Each conflict starts unresolved; take theirs, yours or both, then edit
//! the result by hand if needed. Apply saves the file and marks it
//! resolved (only once every conflict has a result); Cancel or closing the
//! window leaves the file exactly as it was, still in conflict.

use std::path::{Path, PathBuf};

use egui::{Id, RichText, TextEdit};

use crate::git::conflict::{Segment, Sides};
use crate::{theme, widgets};

pub struct MergeTool {
    pub path: PathBuf,
    pub sides: Sides,
    segments: Vec<Segment>,
    /// Per conflict (in order): its result, once chosen.
    pub results: Vec<Option<String>>,
}

pub enum MergePick {
    /// Save this text and mark the file resolved.
    Apply(String),
    Cancel,
}

impl MergeTool {
    pub fn open(path: &Path, sides: Sides) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
        let segments = crate::git::conflict::parse(&text);
        let conflicts = segments
            .iter()
            .filter(|s| matches!(s, Segment::Conflict { .. }))
            .count();
        if conflicts == 0 {
            return Err(format!(
                "{} has no conflict markers left; stage it to mark it resolved",
                path.display()
            ));
        }
        Ok(Self {
            path: path.to_path_buf(),
            sides,
            segments,
            results: vec![None; conflicts],
        })
    }

    pub fn resolved(&self) -> usize {
        self.results.iter().filter(|r| r.is_some()).count()
    }

    /// The whole file with every conflict's result (None while any is
    /// unresolved).
    pub fn content(&self) -> Option<String> {
        let mut out = String::new();
        let mut i = 0;
        for s in &self.segments {
            match s {
                Segment::Common(t) => out.push_str(t),
                Segment::Conflict { .. } => {
                    out.push_str(self.results[i].as_ref()?);
                    i += 1;
                }
            }
        }
        Some(out)
    }

    /// Take a side for conflict `i`: theirs, yours or both (theirs first).
    pub fn take(&mut self, i: usize, theirs: bool, yours: bool) {
        let Some(Segment::Conflict {
            ours, theirs: t, ..
        }) = self
            .segments
            .iter()
            .filter(|s| matches!(s, Segment::Conflict { .. }))
            .nth(i)
        else {
            return;
        };
        let mut text = String::new();
        if theirs {
            text.push_str(t);
        }
        if yours {
            text.push_str(ours);
        }
        self.results[i] = Some(text);
    }
}

pub fn show(ctx: &egui::Context, m: &mut MergeTool) -> Option<MergePick> {
    let c = theme::c();
    let mut pick = None;
    let mut open = true;
    let name = m
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let op = m.sides.operation.map_or("merge", |o| o.name());
    let mono = egui::TextStyle::Monospace;
    egui::Window::new(format!("Resolve conflicts in {name}"))
        .id(Id::unique("merge_tool"))
        .open(&mut open)
        .collapsible(false)
        .default_size([1100.0, 640.0])
        .show(ctx, |ui| {
            ui.label(widgets::dim(format!(
                "During a {op}. {} of {} conflicts resolved.",
                m.resolved(),
                m.results.len()
            )));
            ui.columns(3, |cols| {
                cols[0].label(RichText::new(&m.sides.theirs).strong().color(c.green));
                cols[1].label(RichText::new("Result").strong());
                cols[2].label(RichText::new(&m.sides.ours).strong().color(c.cyan));
            });
            ui.separator();
            let footer = 36.0;
            egui::ScrollArea::vertical()
                .id_salt("merge_rows")
                .max_height((ui.available_height() - footer).max(120.0))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut i = 0;
                    let mut takes: Vec<(usize, bool, bool)> = Vec::new();
                    let mut resets = Vec::new();
                    for segment in &m.segments {
                        match segment {
                            Segment::Common(text) => {
                                ui.add(egui::Label::new(
                                    RichText::new(text.trim_end_matches('\n'))
                                        .text_style(mono.clone())
                                        .color(c.text_dim),
                                ));
                            }
                            Segment::Conflict { ours, theirs, .. } => {
                                let n = i;
                                i += 1;
                                egui::Frame::new()
                                    .fill(c.group_bg)
                                    .corner_radius(4)
                                    .inner_margin(6)
                                    .show(ui, |ui| {
                                        ui.columns(3, |cols| {
                                            // Theirs.
                                            let ui = &mut cols[0];
                                            ui.label(
                                                RichText::new(theirs.trim_end_matches('\n'))
                                                    .text_style(mono.clone())
                                                    .color(c.green),
                                            );
                                            if ui.button("Accept ›").clicked() {
                                                takes.push((n, true, false));
                                            }
                                            // Result.
                                            let ui = &mut cols[1];
                                            match &mut m.results[n] {
                                                Some(result) => {
                                                    let rows = result.lines().count().max(1);
                                                    ui.add(
                                                        TextEdit::multiline(result)
                                                            .id_salt(("merge_result", n))
                                                            .font(mono.clone())
                                                            .desired_width(f32::INFINITY)
                                                            .desired_rows(rows),
                                                    );
                                                    if ui.small_button("Reset").clicked() {
                                                        resets.push(n);
                                                    }
                                                }
                                                None => {
                                                    ui.label(
                                                        RichText::new("Unresolved").color(c.orange),
                                                    );
                                                    ui.horizontal(|ui| {
                                                        if ui.small_button("‹ Theirs").clicked() {
                                                            takes.push((n, true, false));
                                                        }
                                                        if ui.small_button("Both").clicked() {
                                                            takes.push((n, true, true));
                                                        }
                                                        if ui.small_button("Yours ›").clicked() {
                                                            takes.push((n, false, true));
                                                        }
                                                    });
                                                }
                                            }
                                            // Yours.
                                            let ui = &mut cols[2];
                                            ui.label(
                                                RichText::new(ours.trim_end_matches('\n'))
                                                    .text_style(mono.clone())
                                                    .color(c.cyan),
                                            );
                                            if ui.button("‹ Accept").clicked() {
                                                takes.push((n, false, true));
                                            }
                                        });
                                    });
                            }
                        }
                    }
                    for (n, theirs, yours) in takes {
                        m.take(n, theirs, yours);
                    }
                    for n in resets {
                        m.results[n] = None;
                    }
                });
            ui.separator();
            ui.horizontal(|ui| {
                let content = m.content();
                if ui
                    .add_enabled(content.is_some(), egui::Button::new("Apply"))
                    .on_disabled_hover_text("Resolve every conflict first")
                    .on_hover_text("Save the file and mark it resolved")
                    .clicked()
                    && let Some(content) = content
                {
                    pick = Some(MergePick::Apply(content));
                }
                if ui.button("Cancel").clicked() {
                    pick = Some(MergePick::Cancel);
                }
                ui.label(widgets::dim("Cancel leaves the file in conflict."));
            });
        });
    if !open && pick.is_none() {
        pick = Some(MergePick::Cancel);
    }
    pick
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taking_sides_and_editing_builds_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.txt");
        std::fs::write(
            &path,
            "a\n<<<<<<< HEAD\nmine 1\n=======\ntheirs 1\n>>>>>>> feat\nb\n<<<<<<< HEAD\nmine 2\n=======\ntheirs 2\n>>>>>>> feat\nc\n",
        )
        .unwrap();
        let mut m = MergeTool::open(&path, crate::git::conflict::sides(dir.path())).unwrap();
        assert_eq!(m.results.len(), 2);
        assert!(m.content().is_none(), "unresolved");
        m.take(0, true, false);
        m.take(1, false, true);
        // A hand edit to the second result.
        m.results[1] = Some("mine 2, edited\n".into());
        assert_eq!(m.content().unwrap(), "a\ntheirs 1\nb\nmine 2, edited\nc\n");
        m.take(0, true, true);
        assert!(
            m.content().unwrap().starts_with("a\ntheirs 1\nmine 1\nb\n"),
            "both, theirs first"
        );
        // A file without markers can't be opened.
        std::fs::write(&path, "clean\n").unwrap();
        assert!(MergeTool::open(&path, crate::git::conflict::sides(dir.path())).is_err());
    }
}
