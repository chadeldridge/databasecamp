//! System and in-memory clipboard abstractions used by [`Runtime`](super::Runtime).

use std::fmt;

/// Error returned when the system clipboard cannot be accessed.
///
/// The [`Display`](fmt::Display) output is always `"clipboard unavailable"` and never includes
/// clipboard contents or platform error details.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct ClipboardError;

impl fmt::Display for ClipboardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("clipboard unavailable")
    }
}

impl std::error::Error for ClipboardError {}

/// Platform-neutral clipboard backend executed by [`Runtime`](super::Runtime).
pub trait Clipboard: Send {
    /// Reads the current plain-text contents of the clipboard.
    ///
    /// # Errors
    ///
    /// Returns [`ClipboardError`] when no clipboard backend is available or reading fails.
    fn get(&mut self) -> Result<String, ClipboardError>;

    /// Replaces the clipboard contents with `text`.
    ///
    /// # Errors
    ///
    /// Returns [`ClipboardError`] when no clipboard backend is available or writing fails.
    fn set(&mut self, text: &str) -> Result<(), ClipboardError>;
}

/// System clipboard backed lazily by [`arboard::Clipboard`].
///
/// Creation is deferred until the first [`Clipboard::get`] or [`Clipboard::set`] call so
/// application startup never touches the display server.
#[derive(Default)]
pub struct SystemClipboard {
    inner: Option<arboard::Clipboard>,
}

impl SystemClipboard {
    /// Creates an uninitialized [`SystemClipboard`].
    #[must_use]
    pub const fn new() -> Self {
        Self { inner: None }
    }

    fn ensure(&mut self) -> Result<&mut arboard::Clipboard, ClipboardError> {
        if self.inner.is_none() {
            let cb = arboard::Clipboard::new().map_err(|_| ClipboardError)?;
            self.inner = Some(cb);
        }
        self.inner.as_mut().ok_or(ClipboardError)
    }
}

impl fmt::Debug for SystemClipboard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SystemClipboard")
            .field("initialized", &self.inner.is_some())
            .finish()
    }
}

impl Clipboard for SystemClipboard {
    fn get(&mut self) -> Result<String, ClipboardError> {
        self.ensure()?.get_text().map_err(|_| ClipboardError)
    }

    fn set(&mut self, text: &str) -> Result<(), ClipboardError> {
        self.ensure()?
            .set_text(text.to_owned())
            .map_err(|_| ClipboardError)
    }
}

/// Deterministic in-memory [`Clipboard`] implementation for headless tests.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub struct MemoryClipboard {
    /// Text returned by [`Clipboard::get`] and updated by [`Clipboard::set`].
    pub text: Option<String>,
    /// When `true`, both [`Clipboard::get`] and [`Clipboard::set`] return [`ClipboardError`].
    pub fail: bool,
}

impl Clipboard for MemoryClipboard {
    fn get(&mut self) -> Result<String, ClipboardError> {
        if self.fail {
            Err(ClipboardError)
        } else {
            Ok(self.text.clone().unwrap_or_default())
        }
    }

    fn set(&mut self, text: &str) -> Result<(), ClipboardError> {
        if self.fail {
            Err(ClipboardError)
        } else {
            self.text = Some(text.to_owned());
            Ok(())
        }
    }
}
