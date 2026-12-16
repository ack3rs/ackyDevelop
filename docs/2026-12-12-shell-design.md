# ackyDevelop shell design

ackyDevelop grew out of ackyEdit, a Go terminal editor. The original design
called for a native desktop window with an Xcode/IDEA-style layout. The
project chose egui/eframe for a pure Rust implementation and quick iteration.
The other candidates were ratatui, Slint and GTK.

## Implemented shell

The workspace opens a folder into the Project tree and edits files in tabs.
The Project pane, editor and bottom panel share the same background colour.
The custom editor handles wrapping, syntax colouring and completion. The
[user guide](README.md#layout) describes the controls, and the
[visual design](2026-12-12-look-and-feel.md) records the layout and colours.

## Terminal and Makefile actions

The bottom panel runs terminal sessions (#12). Choosing a Makefile target
in the title bar runs it in a new named tab (#24). Run, Debug
and Build use the Makefile's targets too (#60); the run configurations from
#30 are gone. See the [delivery order](plan.md#features-in-order).
