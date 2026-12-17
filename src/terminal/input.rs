//! Keyboard input for a terminal session: egui key events to the bytes the
//! shell expects, using Ghostty's key encoder (so cursor-key modes, Kitty
//! keyboard flags and modifiers follow what the running program asked for).
//!
//! Printable text arrives separately as `egui::Event::Text` and is written
//! as-is. The encoder handles special keys (arrows, Enter, Tab, Escape,
//! Backspace, Home/End, PageUp/Down, F-keys) and Control combinations.
//! ⌘ combinations belong to the app (copy, paste, close tab…).

use egui::{Key, Modifiers};
use ghostty_vt::key::{Action, Event as KeyEvent, Key as GKey, Mods};

use super::session::Session;

/// Ghostty's name for an egui key, and the character it types unshifted.
fn map(key: Key) -> Option<(GKey, Option<char>)> {
    use GKey as G;
    let letter = |g: GKey, c: char| Some((g, Some(c)));
    Some(match key {
        Key::ArrowUp => (G::ArrowUp, None),
        Key::ArrowDown => (G::ArrowDown, None),
        Key::ArrowLeft => (G::ArrowLeft, None),
        Key::ArrowRight => (G::ArrowRight, None),
        Key::Escape => (G::Escape, None),
        Key::Tab => (G::Tab, None),
        Key::Backspace => (G::Backspace, None),
        Key::Enter => (G::Enter, None),
        Key::Insert => (G::Insert, None),
        Key::Delete => (G::Delete, None),
        Key::Home => (G::Home, None),
        Key::End => (G::End, None),
        Key::PageUp => (G::PageUp, None),
        Key::PageDown => (G::PageDown, None),
        Key::Space => (G::Space, Some(' ')),
        Key::F1 => (G::F1, None),
        Key::F2 => (G::F2, None),
        Key::F3 => (G::F3, None),
        Key::F4 => (G::F4, None),
        Key::F5 => (G::F5, None),
        Key::F6 => (G::F6, None),
        Key::F7 => (G::F7, None),
        Key::F8 => (G::F8, None),
        Key::F9 => (G::F9, None),
        Key::F10 => (G::F10, None),
        Key::F11 => (G::F11, None),
        Key::F12 => (G::F12, None),
        Key::A => return letter(G::A, 'a'),
        Key::B => return letter(G::B, 'b'),
        Key::C => return letter(G::C, 'c'),
        Key::D => return letter(G::D, 'd'),
        Key::E => return letter(G::E, 'e'),
        Key::F => return letter(G::F, 'f'),
        Key::G => return letter(G::G, 'g'),
        Key::H => return letter(G::H, 'h'),
        Key::I => return letter(G::I, 'i'),
        Key::J => return letter(G::J, 'j'),
        Key::K => return letter(G::K, 'k'),
        Key::L => return letter(G::L, 'l'),
        Key::M => return letter(G::M, 'm'),
        Key::N => return letter(G::N, 'n'),
        Key::O => return letter(G::O, 'o'),
        Key::P => return letter(G::P, 'p'),
        Key::Q => return letter(G::Q, 'q'),
        Key::R => return letter(G::R, 'r'),
        Key::S => return letter(G::S, 's'),
        Key::T => return letter(G::T, 't'),
        Key::U => return letter(G::U, 'u'),
        Key::V => return letter(G::V, 'v'),
        Key::W => return letter(G::W, 'w'),
        Key::X => return letter(G::X, 'x'),
        Key::Y => return letter(G::Y, 'y'),
        Key::Z => return letter(G::Z, 'z'),
        Key::OpenBracket => (G::BracketLeft, Some('[')),
        Key::CloseBracket => (G::BracketRight, Some(']')),
        Key::Backslash => (G::Backslash, Some('\\')),
        Key::Slash => (G::Slash, Some('/')),
        Key::Minus => (G::Minus, Some('-')),
        Key::Num2 => (G::Digit2, Some('2')),
        Key::Num6 => (G::Digit6, Some('6')),
        _ => return None,
    })
}

/// Keys that never arrive as text, so they always go through the encoder.
fn is_special(key: Key) -> bool {
    matches!(
        key,
        Key::ArrowUp
            | Key::ArrowDown
            | Key::ArrowLeft
            | Key::ArrowRight
            | Key::Escape
            | Key::Tab
            | Key::Backspace
            | Key::Enter
            | Key::Insert
            | Key::Delete
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
            | Key::F1
            | Key::F2
            | Key::F3
            | Key::F4
            | Key::F5
            | Key::F6
            | Key::F7
            | Key::F8
            | Key::F9
            | Key::F10
            | Key::F11
            | Key::F12
    )
}

pub(super) fn mods(m: Modifiers) -> Mods {
    let mut out = Mods::empty();
    if m.shift {
        out |= Mods::SHIFT;
    }
    if m.ctrl {
        out |= Mods::CTRL;
    }
    if m.alt {
        out |= Mods::ALT;
    }
    out
}

impl Session {
    /// The bytes for a key press, or None if the key isn't the terminal's
    /// (⌘ shortcuts, plain printable keys that come as text instead).
    pub fn key_bytes(&mut self, key: Key, m: Modifiers, repeat: bool) -> Option<Vec<u8>> {
        if m.mac_cmd {
            return None;
        }
        if !is_special(key) && !m.ctrl {
            return None;
        }
        let (gkey, unshifted) = map(key)?;
        let mut event = KeyEvent::new().ok()?;
        event
            .set_action(if repeat {
                Action::Repeat
            } else {
                Action::Press
            })
            .set_key(gkey)
            .set_mods(mods(m));
        if let Some(c) = unshifted {
            event.set_unshifted_codepoint(c);
        }
        self.keys.set_options_from_terminal(&self.term);
        let mut out = Vec::new();
        self.keys.encode_to_vec(&event, &mut out).ok()?;
        (!out.is_empty()).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::super::session::{Session, tests::spec};
    use super::*;

    fn bytes(s: &mut Session, key: Key, m: Modifiers) -> Option<Vec<u8>> {
        s.key_bytes(key, m, false)
    }

    #[test]
    fn special_keys_and_control_combinations() {
        let mut s = Session::spawn(&spec(Some("sleep 5")), || {}).unwrap();
        assert_eq!(
            bytes(&mut s, Key::Enter, Modifiers::NONE),
            Some(b"\r".to_vec())
        );
        assert_eq!(
            bytes(&mut s, Key::Tab, Modifiers::NONE),
            Some(b"\t".to_vec())
        );
        assert_eq!(
            bytes(&mut s, Key::Backspace, Modifiers::NONE),
            Some(vec![0x7f])
        );
        assert_eq!(
            bytes(&mut s, Key::Escape, Modifiers::NONE),
            Some(vec![0x1b])
        );
        assert_eq!(
            bytes(&mut s, Key::ArrowUp, Modifiers::NONE),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            bytes(&mut s, Key::C, Modifiers::CTRL),
            Some(vec![0x03]),
            "Ctrl+C"
        );
        assert_eq!(
            bytes(&mut s, Key::D, Modifiers::CTRL),
            Some(vec![0x04]),
            "Ctrl+D"
        );
        assert_eq!(
            bytes(&mut s, Key::L, Modifiers::CTRL),
            Some(vec![0x0c]),
            "Ctrl+L"
        );
    }

    #[test]
    fn command_shortcuts_and_plain_letters_are_not_terminal_keys() {
        let mut s = Session::spawn(&spec(Some("sleep 5")), || {}).unwrap();
        assert_eq!(bytes(&mut s, Key::C, Modifiers::MAC_CMD), None, "⌘C copies");
        assert_eq!(
            bytes(&mut s, Key::A, Modifiers::NONE),
            None,
            "comes as text"
        );
    }

    #[test]
    fn ctrl_c_interrupts_a_running_command() {
        let mut s = Session::spawn(&spec(None), || {}).unwrap();
        s.write(b"sleep 30; echo not-interrupted\r");
        std::thread::sleep(std::time::Duration::from_millis(300));
        let ctrl_c = bytes(&mut s, Key::C, Modifiers::CTRL).unwrap();
        s.write(&ctrl_c);
        s.write(b"echo after-$((1+1))\r");
        super::super::session::tests::pump_until(&mut s, |s| {
            s.screen_lines().iter().any(|l| l.contains("after-2"))
        });
        // `after-2` appearing within pump_until's 5 s limit (not after the
        // 30 s sleep) shows Ctrl+C killed the sleep. Whether the shell then
        // runs the rest of that command list, and whether the terminal
        // echoes "^C", are the system's own choice (CI's macOS doesn't).
    }
}
