//! Raw-mode and alternate-screen guard with panic-safe terminal restoration.

use std::io;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::cursor::{SetCursorStyle, Show};
use crossterm::event::{
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
    supports_keyboard_enhancement,
};
use dbc_app::{State, vim::VimMode};

static TERMINAL_ACTIVE: AtomicBool = AtomicBool::new(false);
static KEYBOARD_ENHANCED: AtomicBool = AtomicBool::new(false);
static PANIC_HOOK_INSTALLED: Once = Once::new();

/// RAII guard entering raw mode and the alternate screen, restoring on [`Drop`].
#[derive(Debug)]
pub struct TerminalGuard {
    active: bool,
    keyboard_enhanced: bool,
}

impl TerminalGuard {
    /// Enters terminal raw mode and the alternate screen, enabling the kitty keyboard
    /// protocol when the terminal advertises support.
    ///
    /// # Errors
    ///
    /// Returns an error if raw mode or the alternate screen cannot be enabled.
    pub fn enter() -> color_eyre::Result<Self> {
        enable_raw_mode()?;
        if let Err(err) = execute!(io::stdout(), EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(err.into());
        }
        TERMINAL_ACTIVE.store(true, Ordering::SeqCst);
        let keyboard_enhanced = if matches!(supports_keyboard_enhancement(), Ok(true)) {
            let flags = KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS;
            let ok = execute!(io::stdout(), PushKeyboardEnhancementFlags(flags)).is_ok();
            if ok {
                KEYBOARD_ENHANCED.store(true, Ordering::SeqCst);
            }
            ok
        } else {
            false
        };
        Ok(Self {
            active: true,
            keyboard_enhanced,
        })
    }

    /// Returns `true` if kitty keyboard enhancement flags were successfully pushed.
    #[must_use]
    pub const fn keyboard_enhanced(&self) -> bool {
        self.keyboard_enhanced
    }

    /// Restores the terminal immediately if this guard is still active.
    pub fn restore(&mut self) {
        if self.active {
            self.active = false;
            restore_if_active();
        }
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

/// Installs a panic hook that restores the terminal before delegating to the
/// previously registered panic hook.
pub fn install_panic_hook() {
    PANIC_HOOK_INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic_info| {
            restore_if_active();
            previous(panic_info);
        }));
    });
}

/// Maps a [`VimMode`] to its terminal cursor shape.
#[must_use]
pub const fn cursor_style_for_mode(mode: VimMode) -> SetCursorStyle {
    match mode {
        VimMode::Normal | VimMode::Visual(_) => SetCursorStyle::SteadyBlock,
        VimMode::Insert => SetCursorStyle::SteadyBar,
        VimMode::Replace | VimMode::OperatorPending => SetCursorStyle::SteadyUnderScore,
    }
}

/// Computes the desired terminal cursor shape for the current application `state`.
#[must_use]
pub fn cursor_style(state: &State) -> SetCursorStyle {
    let searching =
        state.vim.is_searching() || state.pane_search.as_ref().is_some_and(|ps| ps.input_active);
    if searching {
        return SetCursorStyle::SteadyBar;
    }
    if !state.vim_mode() {
        return SetCursorStyle::DefaultUserShape;
    }
    cursor_style_for_mode(state.vim.mode())
}

/// Emits a crossterm [`SetCursorStyle`] sequence to standard output.
///
/// # Errors
///
/// Returns an error if writing to standard output fails.
pub fn set_cursor_style(style: SetCursorStyle) -> io::Result<()> {
    execute!(io::stdout(), style)
}

fn restore_if_active() {
    if KEYBOARD_ENHANCED.swap(false, Ordering::SeqCst) {
        let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
    }
    if TERMINAL_ACTIVE.swap(false, Ordering::SeqCst) {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            SetCursorStyle::DefaultUserShape,
            LeaveAlternateScreen,
            Show
        );
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use crossterm::cursor::SetCursorStyle as Cs;
    use datapack::guard::App;
    use dbc_app::input::{Key, KeyCode};
    use dbc_app::vim::{VimMode as Vm, VisualKind as Vk};
    use dbc_app::{Focus, Message, State, update};

    use super::{cursor_style, cursor_style_for_mode};

    #[test]
    fn cursor_style_maps_modes_and_state() {
        for (mode, want) in [
            (Vm::Normal, Cs::SteadyBlock),
            (Vm::Visual(Vk::Char), Cs::SteadyBlock),
            (Vm::Visual(Vk::Line), Cs::SteadyBlock),
            (Vm::Visual(Vk::Block), Cs::SteadyBlock),
            (Vm::Insert, Cs::SteadyBar),
            (Vm::Replace, Cs::SteadyUnderScore),
            (Vm::OperatorPending, Cs::SteadyUnderScore),
        ] {
            assert_eq!(cursor_style_for_mode(mode), want, "{mode:?}");
        }

        let now = Instant::now();
        let mut s = State::new(Vec::new(), App::Studio);
        s.focus = Focus::Editor;
        let press = |s: &mut State, code| drop(update(s, Message::Key(Key::plain(code)), now));
        assert_eq!(cursor_style(&s), Cs::SteadyBlock);
        press(&mut s, KeyCode::Char('i'));
        assert_eq!(cursor_style(&s), Cs::SteadyBar);
        press(&mut s, KeyCode::Esc);
        press(&mut s, KeyCode::Char('d'));
        assert_eq!(cursor_style(&s), Cs::SteadyUnderScore);
        press(&mut s, KeyCode::Esc);
        press(&mut s, KeyCode::Char('/'));
        assert_eq!(cursor_style(&s), Cs::SteadyBar);
        press(&mut s, KeyCode::Esc);
        s.set_vim_mode(false);
        assert_eq!(cursor_style(&s), Cs::DefaultUserShape);
    }

    #[test]
    fn install_panic_hook_preserves_previous_hook_after_color_eyre_install() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        const PROBE: &str = "dbc-tui-panic-hook-probe";

        let _ = color_eyre::install();
        let previous = std::panic::take_hook();
        let delegated = Arc::new(AtomicBool::new(false));
        let delegated_clone = Arc::clone(&delegated);
        std::panic::set_hook(Box::new(move |info| {
            if info.payload().downcast_ref::<&str>() == Some(&PROBE) {
                delegated_clone.store(true, Ordering::SeqCst);
            } else {
                previous(info);
            }
        }));

        super::install_panic_hook();
        super::install_panic_hook();

        let res = std::panic::catch_unwind(|| std::panic::panic_any(PROBE));
        assert!(res.is_err());
        assert!(delegated.load(Ordering::SeqCst));
    }
}
