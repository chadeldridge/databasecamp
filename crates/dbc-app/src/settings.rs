//! Application settings loading, validation, serialization, and `:set` handling.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::palette::ex::ExError;
use crate::vim::{ClipboardPolicy, VimOptions};

/// Flat option names supported by `:set` and palette tab completion.
pub const SETTING_NAMES: &[&str] = &[
    "vim_mode",
    "use_system_clipboard",
    "relative_line_numbers",
    "smartcase_search",
    "idle_revert_minutes",
    "max_rows",
];

/// Script library configuration nested under `[scripts]` in `settings.toml`.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct ScriptSettings {
    /// Shared script library directories (supports leading `~` and paths relative to `settings.toml`).
    pub libraries: Vec<PathBuf>,
}

/// Persistent user configuration stored in `settings.toml`.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    /// Enable modal Vim editing in the SQL editor and pane navigation.
    pub vim_mode: bool,
    /// Minutes of inactivity before raised access modes revert (`1..=1440`).
    pub idle_revert_minutes: u32,
    /// Maximum rows retained per statement result (`1..=1_000_000`).
    pub max_rows: usize,
    /// Vim engine options nested under `[vim]` in `settings.toml`.
    pub vim: VimOptions,
    /// Script library options nested under `[scripts]` in `settings.toml`.
    pub scripts: ScriptSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            vim_mode: true,
            idle_revert_minutes: 15,
            max_rows: 10_000,
            vim: VimOptions::default(),
            scripts: ScriptSettings::default(),
        }
    }
}

impl Settings {
    /// Expands leading `~` and resolves relative library paths against `settings_dir`.
    #[must_use]
    pub fn library_dirs(&self, settings_dir: &Path) -> Vec<PathBuf> {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
        self.library_dirs_with_home(settings_dir, home.as_deref().map(Path::new))
    }

    /// Expands leading `~` using `home` and resolves relative library paths against `settings_dir`.
    #[must_use]
    pub fn library_dirs_with_home(&self, settings_dir: &Path, home: Option<&Path>) -> Vec<PathBuf> {
        self.scripts
            .libraries
            .iter()
            .map(|raw| expand_library_dir(raw, settings_dir, home))
            .collect()
    }
}

fn expand_library_dir(raw: &Path, settings_dir: &Path, home: Option<&Path>) -> PathBuf {
    if raw == Path::new("~") {
        return home.map_or_else(|| raw.to_path_buf(), Path::to_path_buf);
    }
    if let Ok(rest) = raw.strip_prefix("~") {
        return home.map_or_else(|| raw.to_path_buf(), |h| h.join(rest));
    }
    if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        settings_dir.join(raw)
    }
}

/// Error returned when parsing or validating `settings.toml`.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("{file}:{line}:{col}: {msg}")]
pub struct SettingsError {
    /// Display name of the settings file.
    pub file: String,
    /// One-based line number.
    pub line: usize,
    /// One-based column number.
    pub col: usize,
    /// Human-readable error detail.
    pub msg: String,
}

/// Returns the default `settings.toml` path inside the platform config directory.
#[must_use]
pub fn default_settings_path() -> Option<PathBuf> {
    datapack::paths::project_dirs().map(|dirs| dirs.config_dir().join("settings.toml"))
}

/// Reads and parses an optional TOML configuration file.
///
/// Returns `(default_val(), None)` when `path` is `None` or the file does not exist.
/// Read and parse errors are logged via `tracing::warn!` and returned alongside
/// `default_val()`.
#[must_use]
pub fn load_optional_toml<T, E: std::fmt::Display>(
    path: Option<&Path>,
    default_name: &str,
    default_val: impl FnOnce() -> T,
    parse: impl FnOnce(&str, &str) -> Result<T, E>,
) -> (T, Option<String>) {
    let Some(path) = path else {
        return (default_val(), None);
    };
    let label = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or(default_name);
    let src = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return (default_val(), None),
        Err(err) => {
            let msg = format!("{label}: {err}");
            tracing::warn!(
                path = %path.display(),
                error = %msg,
                file = default_name,
                "failed to read config file"
            );
            return (default_val(), Some(msg));
        }
    };
    match parse(&src, label) {
        Ok(val) => (val, None),
        Err(err) => {
            let msg = err.to_string();
            tracing::warn!(
                path = %path.display(),
                error = %msg,
                file = default_name,
                "failed to parse config file"
            );
            (default_val(), Some(msg))
        }
    }
}

/// Loads and validates `settings.toml`, falling back to [`Settings::default`] on failure.
///
/// Missing files silently return defaults with no error message. Read and parse errors are
/// logged via `tracing::warn!` and returned alongside defaults.
#[must_use]
pub fn load_settings_file(path: Option<&Path>) -> (Settings, Option<String>) {
    load_optional_toml(path, "settings.toml", Settings::default, parse_settings)
}

/// Parses and validates `settings.toml` contents, reporting 1-based line and column on error.
///
/// # Errors
///
/// Returns [`SettingsError`] if the TOML is invalid, contains unknown fields, or has
/// out-of-range numeric values.
pub fn parse_settings(src: &str, file: &str) -> Result<Settings, SettingsError> {
    let settings: Settings = toml::from_str(src).map_err(|err| {
        let (line, col) = span_to_line_col(src, err.span());
        SettingsError {
            file: file.to_owned(),
            line,
            col,
            msg: err.message().to_owned(),
        }
    })?;
    check_range(
        src,
        file,
        "idle_revert_minutes",
        u64::from(settings.idle_revert_minutes),
        1,
        1440,
    )?;
    check_range(
        src,
        file,
        "max_rows",
        u64::try_from(settings.max_rows).unwrap_or(u64::MAX),
        1,
        1_000_000,
    )?;
    Ok(settings)
}

fn check_range(
    src: &str,
    file: &str,
    key: &str,
    val: u64,
    min: u64,
    max: u64,
) -> Result<(), SettingsError> {
    if (min..=max).contains(&val) {
        return Ok(());
    }
    let (line, col) = find_key_line_col(src, key);
    Err(SettingsError {
        file: file.to_owned(),
        line,
        col,
        msg: format!("{key} must be between {min} and {max}, got {val}"),
    })
}

/// Serializes `settings` as formatted TOML.
#[must_use]
pub fn render_settings(settings: &Settings) -> String {
    toml::to_string_pretty(settings).unwrap_or_default()
}

/// Applies one or more `:set` expressions left-to-right atomically.
///
/// Supported forms for flat names in [`SETTING_NAMES`]:
/// - `name` — turn a boolean option on
/// - `noname` — turn a boolean option off
/// - `name!` — toggle a boolean option
/// - `name?` — query the current value
/// - `name=value` — assign a value
///
/// # Errors
///
/// Returns [`ExError::Syntax`] if any expression is invalid; callers keep the original
/// [`Settings`] unchanged on error.
pub fn apply_set(
    settings: &Settings,
    args: &[String],
) -> Result<(Settings, Option<String>), ExError> {
    let mut next = settings.clone();
    let mut replies = Vec::new();
    for raw in args {
        let expr = raw.trim();
        if expr.is_empty() {
            continue;
        }
        if let Some(name) = expr.strip_suffix('?') {
            replies.push(query_option(&next, name)?);
        } else if let Some((name, value)) = expr.split_once('=') {
            assign_option(&mut next, name, value)?;
        } else if let Some(name) = expr.strip_suffix('!') {
            toggle_bool(&mut next, name)?;
        } else if let Some(name) = expr.strip_prefix("no")
            && is_bool_option(name)
        {
            set_bool(&mut next, name, false)?;
        } else if is_bool_option(expr) {
            set_bool(&mut next, expr, true)?;
        } else if SETTING_NAMES.contains(&expr) {
            return Err(ExError::Syntax(format!(
                "option `{expr}` requires `=value` or `?`"
            )));
        } else {
            return Err(ExError::Syntax(format!("unknown option `{expr}`")));
        }
    }
    let reply = (!replies.is_empty()).then(|| replies.join(", "));
    Ok((next, reply))
}

fn bool_option_mut<'a>(settings: &'a mut Settings, name: &str) -> Result<&'a mut bool, ExError> {
    match name {
        "vim_mode" => Ok(&mut settings.vim_mode),
        "relative_line_numbers" => Ok(&mut settings.vim.relative_line_numbers),
        "smartcase_search" => Ok(&mut settings.vim.smartcase_search),
        _ if SETTING_NAMES.contains(&name) => {
            Err(ExError::Syntax(format!("option `{name}` is not a boolean")))
        }
        _ => Err(ExError::Syntax(format!("unknown option `{name}`"))),
    }
}

fn is_bool_option(name: &str) -> bool {
    matches!(
        name,
        "vim_mode" | "relative_line_numbers" | "smartcase_search"
    )
}

fn set_bool(settings: &mut Settings, name: &str, value: bool) -> Result<(), ExError> {
    *bool_option_mut(settings, name)? = value;
    Ok(())
}

fn toggle_bool(settings: &mut Settings, name: &str) -> Result<(), ExError> {
    let slot = bool_option_mut(settings, name)?;
    *slot = !*slot;
    Ok(())
}

fn query_option(settings: &Settings, name: &str) -> Result<String, ExError> {
    let val = match name {
        "vim_mode" => settings.vim_mode.to_string(),
        "use_system_clipboard" => clipboard_policy_name(settings.vim.use_system_clipboard).into(),
        "relative_line_numbers" => settings.vim.relative_line_numbers.to_string(),
        "smartcase_search" => settings.vim.smartcase_search.to_string(),
        "idle_revert_minutes" => settings.idle_revert_minutes.to_string(),
        "max_rows" => settings.max_rows.to_string(),
        _ => return Err(ExError::Syntax(format!("unknown option `{name}`"))),
    };
    Ok(format!("{name}={val}"))
}

fn assign_option(settings: &mut Settings, name: &str, value: &str) -> Result<(), ExError> {
    match name {
        "vim_mode" | "relative_line_numbers" | "smartcase_search" => {
            let parsed = parse_bool(name, value)?;
            set_bool(settings, name, parsed)?;
        }
        "use_system_clipboard" => {
            settings.vim.use_system_clipboard = match value {
                "always" => ClipboardPolicy::Always,
                "never" => ClipboardPolicy::Never,
                "on_yank" => ClipboardPolicy::OnYank,
                _ => {
                    return Err(ExError::Syntax(format!(
                        "invalid value `{value}` for `use_system_clipboard` (expected always, never, or on_yank)"
                    )));
                }
            };
        }
        "idle_revert_minutes" => {
            let parsed: u32 = value.parse().map_err(|_| {
                ExError::Syntax(format!(
                    "invalid integer `{value}` for `idle_revert_minutes`"
                ))
            })?;
            if !(1..=1440).contains(&parsed) {
                return Err(ExError::Syntax(
                    "idle_revert_minutes must be between 1 and 1440".into(),
                ));
            }
            settings.idle_revert_minutes = parsed;
        }
        "max_rows" => {
            let parsed: usize = value.parse().map_err(|_| {
                ExError::Syntax(format!("invalid integer `{value}` for `max_rows`"))
            })?;
            if !(1..=1_000_000).contains(&parsed) {
                return Err(ExError::Syntax(
                    "max_rows must be between 1 and 1000000".into(),
                ));
            }
            settings.max_rows = parsed;
        }
        _ => return Err(ExError::Syntax(format!("unknown option `{name}`"))),
    }
    Ok(())
}

fn parse_bool(name: &str, value: &str) -> Result<bool, ExError> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(ExError::Syntax(format!(
            "invalid boolean `{value}` for `{name}` (expected true or false)"
        ))),
    }
}

const fn clipboard_policy_name(policy: ClipboardPolicy) -> &'static str {
    match policy {
        ClipboardPolicy::Always => "always",
        ClipboardPolicy::Never => "never",
        ClipboardPolicy::OnYank => "on_yank",
    }
}

/// Converts a byte span from `toml::de::Error::span()` into 1-based `(line, col)`.
fn span_to_line_col(src: &str, span: Option<std::ops::Range<usize>>) -> (usize, usize) {
    let Some(range) = span else {
        return (1, 1);
    };
    let mut offset = range.start.min(src.len());
    while offset > 0 && !src.is_char_boundary(offset) {
        offset -= 1;
    }
    let prefix = &src[..offset];
    let line = 1 + prefix.bytes().filter(|&b| b == b'\n').count();
    let line_start = prefix.rfind('\n').map_or(0, |i| i + 1);
    let col = 1 + prefix[line_start..].chars().count();
    (line, col)
}

fn find_key_line_col(src: &str, key: &str) -> (usize, usize) {
    for (idx, line) in src.lines().enumerate() {
        let trimmed = line.trim_start();
        if let Some(after) = trimmed.strip_prefix(key)
            && after.trim_start().starts_with('=')
        {
            let col = 1 + line.chars().count().saturating_sub(trimmed.chars().count());
            return (idx + 1, col);
        }
    }
    (1, 1)
}
