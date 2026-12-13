//! Translation from `crossterm` key events to front-end-neutral [`Key`]s.

use crossterm::event::{KeyCode as CtKeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use dbc_app::input::{Key, KeyCode, Modifiers};

/// Maps a `crossterm` [`KeyEvent`] to a normalized [`Key`].
///
/// Key release events and unsupported key codes return `None`. `BackTab`
/// without `Ctrl`, `Alt`, or `Super` maps to [`KeyCode::BackTab`] with
/// `shift = false`; when combined with `Ctrl`, `Alt`, or `Super`, it maps to
/// [`KeyCode::Tab`] with `shift = true` so chords like `ctrl-shift-tab` match
/// consistently across terminals.
#[must_use]
pub fn map_key(ev: KeyEvent) -> Option<Key> {
    if ev.kind == KeyEventKind::Release {
        return None;
    }

    let mut mods = Modifiers {
        ctrl: ev.modifiers.contains(KeyModifiers::CONTROL),
        alt: ev.modifiers.contains(KeyModifiers::ALT),
        shift: ev.modifiers.contains(KeyModifiers::SHIFT),
        super_: ev.modifiers.contains(KeyModifiers::SUPER),
    };

    let code = match ev.code {
        CtKeyCode::Char(c) => KeyCode::Char(c),
        CtKeyCode::F(n) if (1..=24).contains(&n) => KeyCode::F(n),
        CtKeyCode::Up => KeyCode::Up,
        CtKeyCode::Down => KeyCode::Down,
        CtKeyCode::Left => KeyCode::Left,
        CtKeyCode::Right => KeyCode::Right,
        CtKeyCode::Enter => KeyCode::Enter,
        CtKeyCode::Esc => KeyCode::Esc,
        CtKeyCode::Tab => KeyCode::Tab,
        CtKeyCode::BackTab => {
            if mods.ctrl || mods.alt || mods.super_ {
                mods.shift = true;
                KeyCode::Tab
            } else {
                mods.shift = false;
                KeyCode::BackTab
            }
        }
        CtKeyCode::Backspace => KeyCode::Backspace,
        CtKeyCode::Delete => KeyCode::Delete,
        CtKeyCode::Home => KeyCode::Home,
        CtKeyCode::End => KeyCode::End,
        CtKeyCode::PageUp => KeyCode::PageUp,
        CtKeyCode::PageDown => KeyCode::PageDown,
        CtKeyCode::Insert => KeyCode::Insert,
        _ => return None,
    };

    Some(Key::new(code, mods))
}
