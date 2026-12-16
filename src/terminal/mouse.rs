//! Mouse input for programs that ask for it (vim `mouse=a`, htop, less,
//! tmux): clicks, drags, motion and the wheel become escape sequences via
//! Ghostty's mouse encoder, in whatever protocol the program turned on.
//!
//! Without tracking, the wheel scrolls our scrollback, or, on the
//! alternate screen (a full-screen program without mouse support), sends
//! arrow keys, the way other terminals do ("alternate scroll").

use egui::Modifiers;
use ghostty_vt::mouse::{Action, Button, EncoderSize, Event as MouseEvent, Position};

use super::input::mods;
use super::session::Session;

/// The grid's geometry in physical pixels, for turning positions into cells.
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    pub width: u32,
    pub height: u32,
    pub cell_width: u32,
    pub cell_height: u32,
}

/// An egui pointer button as Ghostty's.
pub fn button(b: egui::PointerButton) -> Button {
    match b {
        egui::PointerButton::Primary => Button::Left,
        egui::PointerButton::Secondary => Button::Right,
        egui::PointerButton::Middle => Button::Middle,
        egui::PointerButton::Extra1 => Button::Eight,
        egui::PointerButton::Extra2 => Button::Nine,
    }
}

impl Session {
    /// Bytes reporting a mouse event to the program, or nothing when it
    /// didn't ask for this kind of event. `pos` is in physical pixels from
    /// the grid's top-left; `held` is whether any button is down (motion
    /// reports depend on it).
    pub fn mouse_bytes(
        &mut self,
        action: Action,
        button: Option<Button>,
        m: Modifiers,
        pos: (f32, f32),
        geo: Geometry,
        held: bool,
    ) -> Vec<u8> {
        let Ok(mut event) = MouseEvent::new() else {
            return Vec::new();
        };
        event
            .set_action(action)
            .set_button(button)
            .set_mods(mods(m))
            .set_position(Position { x: pos.0, y: pos.1 });
        self.mouse
            .set_options_from_terminal(&self.term)
            .set_size(EncoderSize {
                screen_width: geo.width.max(1),
                screen_height: geo.height.max(1),
                cell_width: geo.cell_width.max(1),
                cell_height: geo.cell_height.max(1),
                padding_top: 0,
                padding_bottom: 0,
                padding_right: 0,
                padding_left: 0,
            })
            .set_any_button_pressed(held);
        let mut out = Vec::new();
        let _ = self.mouse.encode_to_vec(&event, &mut out);
        out
    }

    /// Bytes for `lines` wheel steps (negative is up) at `pos`, when the
    /// program should get them: as wheel buttons when it tracks the mouse,
    /// as arrow keys on the alternate screen. `None` means scroll our
    /// scrollback instead.
    pub fn wheel_bytes(
        &mut self,
        lines: i32,
        m: Modifiers,
        pos: (f32, f32),
        geo: Geometry,
    ) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        if self.mouse_tracking() {
            let b = if lines < 0 {
                Button::Four
            } else {
                Button::Five
            };
            for _ in 0..lines.unsigned_abs() {
                out.extend(self.mouse_bytes(Action::Press, Some(b), m, pos, geo, false));
            }
            return Some(out);
        }
        if self.alt_screen() {
            let key = if lines < 0 {
                egui::Key::ArrowUp
            } else {
                egui::Key::ArrowDown
            };
            for _ in 0..lines.unsigned_abs() {
                out.extend(self.key_bytes(key, Modifiers::NONE, false)?);
            }
            return Some(out);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::session::tests::{pump_until, spec};
    use super::*;

    const GEO: Geometry = Geometry {
        width: 800,
        height: 480,
        cell_width: 10,
        cell_height: 20,
    };

    #[test]
    fn nothing_is_reported_until_the_program_asks() {
        let mut s = Session::spawn(&spec(Some("sleep 5")), || {}).unwrap();
        assert!(!s.mouse_tracking());
        let bytes = s.mouse_bytes(
            Action::Press,
            Some(Button::Left),
            Modifiers::NONE,
            (5.0, 5.0),
            GEO,
            false,
        );
        assert!(bytes.is_empty());
        assert_eq!(s.wheel_bytes(-1, Modifiers::NONE, (5.0, 5.0), GEO), None);
    }

    #[test]
    fn clicks_and_wheel_use_the_protocol_the_program_chose() {
        // Normal tracking (1000) with SGR encoding (1006), like vim and htop.
        let cmd = "printf '\\033[?1000h\\033[?1006h'; echo ready; sleep 5";
        let mut s = Session::spawn(&spec(Some(cmd)), || {}).unwrap();
        pump_until(&mut s, |s| {
            s.screen_lines().iter().any(|l| l.contains("ready"))
        });
        assert!(s.mouse_tracking());
        // Column 3, row 2 (1-based in SGR): x = 25px, y = 25px.
        let press = s.mouse_bytes(
            Action::Press,
            Some(Button::Left),
            Modifiers::NONE,
            (25.0, 25.0),
            GEO,
            false,
        );
        assert_eq!(press, b"\x1b[<0;3;2M");
        let release = s.mouse_bytes(
            Action::Release,
            Some(Button::Left),
            Modifiers::NONE,
            (25.0, 25.0),
            GEO,
            false,
        );
        assert_eq!(release, b"\x1b[<0;3;2m");
        let up = s.wheel_bytes(-2, Modifiers::NONE, (5.0, 5.0), GEO).unwrap();
        assert_eq!(up, b"\x1b[<64;1;1M\x1b[<64;1;1M");
        let down = s.wheel_bytes(1, Modifiers::NONE, (5.0, 5.0), GEO).unwrap();
        assert_eq!(down, b"\x1b[<65;1;1M");
    }

    #[test]
    fn the_wheel_sends_arrows_to_full_screen_programs_without_mouse() {
        let cmd = "printf '\\033[?1049h'; echo ready; sleep 5";
        let mut s = Session::spawn(&spec(Some(cmd)), || {}).unwrap();
        pump_until(&mut s, |s| {
            s.screen_lines().iter().any(|l| l.contains("ready"))
        });
        assert!(s.alt_screen() && !s.mouse_tracking());
        let bytes = s.wheel_bytes(2, Modifiers::NONE, (5.0, 5.0), GEO).unwrap();
        assert_eq!(bytes, b"\x1b[B\x1b[B");
    }
}
