//! Terminal event loop, startup wiring, and runtime integration.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::cursor::SetCursorStyle;
use crossterm::event::{Event, EventStream};
use datapack::config::{ConfigError, default_profiles_path, load_profiles};
use datapack::credential::{CredentialKey, KeyringStore, SecretStore, SecretString, StoreError};
use datapack::guard::App;
use datapack::history::HistoryStore;
use datapack::registry::GearRegistry;
use datapack::session::{SessionContext, default_runtime_dir};
use dbc_app::keymap::{Keymap, default_keymap_path, parse_keymap};
use dbc_app::settings::{Settings, default_settings_path, parse_settings};
use dbc_app::{Message, Runtime, State, update};
use futures_util::{Stream, StreamExt};
use ratatui::Terminal;
use ratatui::backend::{Backend, CrosstermBackend};
use tokio::sync::mpsc;
use tokio::time::MissedTickBehavior;

use crate::event::map_key;
use crate::terminal::{self, TerminalGuard};
use crate::view::view;

const TICK_INTERVAL: Duration = Duration::from_secs(1);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);
const NO_KITTY_HINT: &str = "Ctrl+Shift+P unavailable in this terminal; use Ctrl+P";

fn apply_keyboard_hint(state: &mut State, keyboard_enhanced: bool) {
    if !keyboard_enhanced && state.status.message.is_none() {
        state.status.set_info(NO_KITTY_HINT);
    }
}

/// Configuration for launching the terminal front end.
#[derive(Clone, Debug)]
pub struct AppConfig {
    /// Which application binary is running (`Studio` or `Scout`).
    pub app: App,
    /// Optional override path to `connections.toml`.
    pub profiles_path: Option<PathBuf>,
    /// Optional override path to `settings.toml` (reserved for Phase 2d).
    pub settings_path: Option<PathBuf>,
    /// Optional override path to `keymap.toml`.
    pub keymap_path: Option<PathBuf>,
    /// Optional profile name to connect automatically on startup.
    pub initial_connection: Option<String>,
}

struct UnavailableStore {
    reason: String,
}

impl SecretStore for UnavailableStore {
    fn get(&self, _: &CredentialKey) -> Result<SecretString, StoreError> {
        Err(StoreError::Unavailable(self.reason.clone()))
    }
    fn set(&self, _: &CredentialKey, _: &SecretString) -> Result<(), StoreError> {
        Err(StoreError::Unavailable(self.reason.clone()))
    }
    fn delete(&self, _: &CredentialKey) -> Result<(), StoreError> {
        Err(StoreError::Unavailable(self.reason.clone()))
    }
}

fn build_secret_store() -> Arc<dyn SecretStore> {
    match KeyringStore::new() {
        Ok(store) => Arc::new(store),
        Err(err) => {
            let reason = match err {
                StoreError::Unavailable(msg) => msg,
                other => other.to_string(),
            };
            tracing::warn!(reason = %reason, "OS keychain unavailable; keyring credentials will fail");
            Arc::new(UnavailableStore { reason })
        }
    }
}

fn build_session_context(idle_revert: Duration) -> SessionContext {
    let mut registry = GearRegistry::new();
    registry.register(Arc::new(gear_postgres::PostgresDriver));
    registry.register(Arc::new(gear_mysql::MySqlDriver));
    let runtime_dir = default_runtime_dir().unwrap_or_else(|| std::env::temp_dir().join("dbc-run"));

    SessionContext {
        registry,
        secrets: build_secret_store(),
        vault: None,
        idle_revert,
        runtime_dir,
    }
}

fn load_settings_file(path: Option<&std::path::Path>) -> (Settings, Option<String>) {
    let Some(path) = path else {
        return (Settings::default(), None);
    };
    let label = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("settings.toml");
    let src = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return (Settings::default(), None),
        Err(err) => {
            let msg = format!("{label}: {err}");
            tracing::warn!(path = %path.display(), error = %msg, "failed to read settings");
            return (Settings::default(), Some(msg));
        }
    };
    match parse_settings(&src, label) {
        Ok(settings) => (settings, None),
        Err(err) => {
            let msg = err.to_string();
            tracing::warn!(path = %path.display(), error = %msg, "failed to parse settings");
            (Settings::default(), Some(msg))
        }
    }
}

fn load_keymap_file(path: Option<&std::path::Path>) -> (Keymap, Option<String>) {
    let Some(path) = path else {
        return (Keymap::from_registry(), None);
    };
    let label = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("keymap.toml");
    let src = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return (Keymap::from_registry(), None);
        }
        Err(err) => {
            let msg = format!("{label}: {err}");
            tracing::warn!(path = %path.display(), error = %msg, "failed to read keymap");
            return (Keymap::from_registry(), Some(msg));
        }
    };
    match parse_keymap(&src, label) {
        Ok(bindings) => (Keymap::from_registry().with_user(bindings), None),
        Err(err) => {
            let msg = err.to_string();
            tracing::warn!(path = %path.display(), error = %msg, "failed to parse keymap");
            (Keymap::from_registry(), Some(msg))
        }
    }
}

fn load_initial_state(cfg: AppConfig) -> State {
    let AppConfig {
        app,
        profiles_path,
        settings_path,
        keymap_path,
        initial_connection,
    } = cfg;
    let resolved_path = profiles_path.or_else(default_profiles_path);
    let (profiles, load_error) = match resolved_path.as_deref() {
        Some(path) => match load_profiles(path) {
            Ok(file) => (file.connections, None),
            Err(ConfigError::Io(err)) if err.kind() == io::ErrorKind::NotFound => {
                (Vec::new(), None)
            }
            Err(err) => {
                tracing::warn!(path = %path.display(), error = %err, "failed to load profiles");
                (Vec::new(), Some(err.to_string()))
            }
        },
        None => (Vec::new(), None),
    };
    let resolved_settings_path = settings_path.or_else(default_settings_path);
    let (settings, settings_error) = load_settings_file(resolved_settings_path.as_deref());
    let resolved_keymap_path = keymap_path.or_else(default_keymap_path);
    let (keymap, keymap_error) = load_keymap_file(resolved_keymap_path.as_deref());

    let mut state = State::new(profiles, app);
    state.apply_settings(settings);
    state.keymap = keymap;
    state.connections.profiles_path = resolved_path;
    state.initial_connection = initial_connection;
    let mut errors = Vec::new();
    if let Some(err) = load_error {
        errors.push(err);
    }
    if let Some(err) = settings_error {
        state.config_errors.push(err.clone());
        errors.push(err);
    }
    if let Some(err) = keymap_error {
        state.config_errors.push(err.clone());
        errors.push(err);
    }
    if !errors.is_empty() {
        state.status.set_error(errors.join("; "));
    }
    state
}

fn dispatch(
    state: &mut State,
    runtime: &Runtime,
    tx: &mpsc::UnboundedSender<Message>,
    msg: Message,
) {
    for effect in update(state, msg, Instant::now()) {
        runtime.spawn(effect, tx.clone());
    }
}

/// Runs the interactive terminal application until the user quits.
///
/// # Errors
///
/// Returns an error if the Tokio runtime, terminal, or event stream fails.
///
/// # Panics
///
/// In debug builds, panics after entering the terminal guard when
/// `DBC_TEST_PANIC=1` is set to allow verifying panic-safe terminal recovery.
pub fn run(cfg: AppConfig) -> color_eyre::Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    let app = cfg.app;
    let resolved_settings_path = cfg.settings_path.clone().or_else(default_settings_path);
    let mut state = load_initial_state(cfg);
    let runtime = Runtime::new(
        rt.handle().clone(),
        build_session_context(state.idle_revert),
        app,
    )
    .with_settings_path(resolved_settings_path)
    .with_history_path(HistoryStore::default_path());

    terminal::install_panic_hook();
    let mut guard = TerminalGuard::enter()?;
    apply_keyboard_hint(&mut state, guard.keyboard_enhanced());

    #[cfg(debug_assertions)]
    assert!(
        std::env::var_os("DBC_TEST_PANIC").is_none_or(|v| v != "1"),
        "forced panic via DBC_TEST_PANIC=1"
    );

    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    terminal.clear()?;

    let result = rt.block_on(async {
        run_loop(
            &mut terminal,
            &mut state,
            &runtime,
            EventStream::new(),
            terminal::set_cursor_style,
        )
        .await
    });

    guard.restore();
    rt.shutdown_timeout(SHUTDOWN_TIMEOUT);
    result
}

/// Drives the TEA event loop until `state.quit` is set or `events` ends.
///
/// # Errors
///
/// Returns an error if drawing fails or `events` yields an I/O error.
#[doc(hidden)]
pub async fn run_with_events<B, S>(
    terminal: &mut Terminal<B>,
    state: &mut State,
    runtime: &Runtime,
    events: S,
) -> color_eyre::Result<()>
where
    B: Backend,
    B::Error: std::error::Error + Send + Sync + 'static,
    S: Stream<Item = io::Result<Event>> + Unpin,
{
    run_loop(terminal, state, runtime, events, |_| Ok(())).await
}

async fn run_loop<B, S, F>(
    terminal: &mut Terminal<B>,
    state: &mut State,
    runtime: &Runtime,
    mut events: S,
    mut on_cursor: F,
) -> color_eyre::Result<()>
where
    B: Backend,
    B::Error: std::error::Error + Send + Sync + 'static,
    S: Stream<Item = io::Result<Event>> + Unpin,
    F: FnMut(SetCursorStyle) -> io::Result<()>,
{
    let (tx, mut rx) = mpsc::unbounded_channel();
    dispatch(state, runtime, &tx, Message::Started);

    let mut tick = tokio::time::interval(TICK_INTERVAL);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    tick.tick().await;
    let mut last_cursor = None;

    while !state.quit {
        terminal.draw(|frame| view(state, frame, Instant::now()))?;
        let desired = terminal::cursor_style(state);
        if last_cursor != Some(desired) {
            on_cursor(desired)?;
            last_cursor = Some(desired);
        }

        tokio::select! {
            maybe_ev = events.next() => {
                match maybe_ev {
                    Some(Ok(Event::Key(ev))) => {
                        if let Some(key) = map_key(ev) {
                            dispatch(state, runtime, &tx, Message::Key(key));
                        }
                    }
                    Some(Ok(_)) => {
                        // Resize and other terminal events redraw on the next iteration.
                    }
                    Some(Err(err)) => return Err(err.into()),
                    None => break,
                }
            }
            maybe_msg = rx.recv() => {
                if let Some(msg) = maybe_msg {
                    dispatch(state, runtime, &tx, msg);
                }
            }
            _ = tick.tick() => {
                dispatch(state, runtime, &tx, Message::Tick(Instant::now()));
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dbc_app::Level;

    fn cfg_with_profiles(path: PathBuf) -> AppConfig {
        AppConfig {
            app: App::Studio,
            profiles_path: Some(path),
            settings_path: None,
            keymap_path: None,
            initial_connection: None,
        }
    }

    #[test]
    fn missing_and_malformed_profiles_files() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let missing = tmp.path().join("missing.toml");
        let state = load_initial_state(cfg_with_profiles(missing.clone()));
        assert!(state.connections.profiles.is_empty());
        assert_eq!(state.connections.profiles_path, Some(missing));
        assert!(state.status.message.is_none());

        let bad = tmp.path().join("bad.toml");
        std::fs::write(&bad, "[[connection]\nbroken = [").expect("write bad toml");
        let state = load_initial_state(cfg_with_profiles(bad));
        assert!(state.connections.profiles.is_empty());
        assert_eq!(
            state.status.message.as_ref().map(|m| m.level),
            Some(Level::Error)
        );
    }

    #[test]
    fn bad_file_starts_with_defaults_and_error() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let bad = tmp.path().join("settings.toml");
        std::fs::write(&bad, "unknown_key = true\n").expect("write bad settings");
        let cfg = AppConfig {
            app: App::Studio,
            profiles_path: Some(tmp.path().join("missing-profiles.toml")),
            settings_path: Some(bad),
            keymap_path: None,
            initial_connection: None,
        };
        let state = load_initial_state(cfg);
        assert_eq!(state.settings, dbc_app::settings::Settings::default());
        assert_eq!(state.config_errors.len(), 1);
        assert!(
            state.config_errors[0].starts_with("settings.toml:1:"),
            "unexpected error: {}",
            state.config_errors[0]
        );
        let status = state.status.message.as_ref().expect("status error");
        assert_eq!(status.level, Level::Error);
        assert!(status.text.contains("settings.toml:1:"));
    }

    #[test]
    fn valid_settings_file_loads_and_syncs_state() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("settings.toml");
        std::fs::write(
            &path,
            "vim_mode = false\nidle_revert_minutes = 30\nmax_rows = 250\n[vim]\nrelative_line_numbers = false\n",
        )
        .expect("write settings");
        let cfg = AppConfig {
            app: App::Studio,
            profiles_path: Some(tmp.path().join("missing-profiles.toml")),
            settings_path: Some(path),
            keymap_path: None,
            initial_connection: None,
        };
        let state = load_initial_state(cfg);
        assert!(state.config_errors.is_empty());
        assert!(state.status.message.is_none());
        assert!(!state.vim_mode());
        assert_eq!(state.idle_revert, Duration::from_mins(30));
        assert_eq!(state.settings.max_rows, 250);
        assert!(!state.vim_options.relative_line_numbers);
    }

    #[test]
    fn bad_keymap_file_starts_with_defaults_and_error() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let bad = tmp.path().join("keymap.toml");
        std::fs::write(
            &bad,
            "[[bind]]\nkeys = \"ctrl-p\"\ncommand = \"focus grid\"\n\n[[bind]]\nkeys = \"ctrl-\"\ncommand = \"run\"\n",
        )
        .expect("write bad keymap");
        let cfg = AppConfig {
            app: App::Studio,
            profiles_path: Some(tmp.path().join("missing-profiles.toml")),
            settings_path: Some(tmp.path().join("missing-settings.toml")),
            keymap_path: Some(bad),
            initial_connection: None,
        };
        let state = load_initial_state(cfg);
        assert_eq!(state.keymap, Keymap::from_registry());
        assert_eq!(state.config_errors.len(), 1);
        assert!(
            state.config_errors[0].starts_with("keymap.toml:6:"),
            "unexpected error: {}",
            state.config_errors[0]
        );
        let status = state.status.message.as_ref().expect("status error");
        assert_eq!(status.level, Level::Error);
        assert!(status.text.contains("keymap.toml:6:"));
    }

    #[test]
    fn valid_keymap_file_loads_user_bindings() {
        use dbc_app::command::{Args, CommandId};
        use dbc_app::keymap::{Context, Resolution, parse_keys};
        use dbc_app::{Focus, OverlayKind};

        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("keymap.toml");
        std::fs::write(
            &path,
            "[[bind]]\ncontext = \"editor\"\nkeys = \"ctrl-p\"\ncommand = \"focus grid\"\n",
        )
        .expect("write keymap");
        let cfg = AppConfig {
            app: App::Studio,
            profiles_path: Some(tmp.path().join("missing-profiles.toml")),
            settings_path: Some(tmp.path().join("missing-settings.toml")),
            keymap_path: Some(path),
            initial_connection: None,
        };
        let state = load_initial_state(cfg);
        assert!(state.config_errors.is_empty());
        assert!(state.status.message.is_none());
        let ctx = Context {
            focus: Focus::Editor,
            overlay: OverlayKind::None,
            vim: None,
            connected: false,
        };
        let keys = parse_keys("ctrl-p").expect("valid key");
        assert_eq!(
            state.keymap.resolve(&ctx, &keys),
            Resolution::Command(
                CommandId::Focus,
                Args {
                    bang: false,
                    values: vec!["grid".to_owned()],
                }
            )
        );
    }

    #[test]
    fn unavailable_store_reports_error_on_all_ops() {
        let store = UnavailableStore {
            reason: "no keychain".to_owned(),
        };
        let key = CredentialKey::new("db").expect("valid key");
        let secret = SecretString::from("top-secret");
        assert!(matches!(store.get(&key), Err(StoreError::Unavailable(_))));
        assert!(matches!(
            store.set(&key, &secret),
            Err(StoreError::Unavailable(_))
        ));
        assert!(matches!(
            store.delete(&key),
            Err(StoreError::Unavailable(_))
        ));
    }

    #[test]
    fn keyboard_hint_respects_enhancement_and_existing_status() {
        let mut s = State::new(Vec::new(), App::Studio);
        apply_keyboard_hint(&mut s, true);
        assert!(s.status.message.is_none());

        apply_keyboard_hint(&mut s, false);
        let msg = s.status.message.as_ref().expect("hint message");
        assert_eq!(msg.level, Level::Info);
        assert_eq!(msg.text, NO_KITTY_HINT);

        let mut with_err = State::new(Vec::new(), App::Studio);
        with_err.status.set_error("settings.toml:1:1: bad");
        apply_keyboard_hint(&mut with_err, false);
        let err = with_err.status.message.as_ref().expect("error preserved");
        assert_eq!(err.level, Level::Error);
        assert_eq!(err.text, "settings.toml:1:1: bad");
    }
}
