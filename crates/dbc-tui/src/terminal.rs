//! Raw-mode and alternate-screen guard with panic-safe terminal restoration.

use std::io;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::cursor::Show;
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

static TERMINAL_ACTIVE: AtomicBool = AtomicBool::new(false);
static PANIC_HOOK_INSTALLED: Once = Once::new();

/// RAII guard entering raw mode and the alternate screen, restoring on [`Drop`].
#[derive(Debug)]
pub struct TerminalGuard {
    active: bool,
}

impl TerminalGuard {
    /// Enters terminal raw mode and the alternate screen.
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
        Ok(Self { active: true })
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

/// Installs a `color_eyre` panic hook that restores the terminal before
/// printing the panic report.
pub fn install_panic_hook() {
    PANIC_HOOK_INSTALLED.call_once(|| {
        let (panic_hook, eyre_hook) = color_eyre::config::HookBuilder::default().into_hooks();
        let panic_hook = panic_hook.into_panic_hook();
        std::panic::set_hook(Box::new(move |panic_info| {
            restore_if_active();
            panic_hook(panic_info);
        }));
        let _ = eyre_hook.install();
    });
}

fn restore_if_active() {
    if TERMINAL_ACTIVE.swap(false, Ordering::SeqCst) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, Show);
    }
}
