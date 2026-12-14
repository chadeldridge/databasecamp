//! Terminal event loop, startup wiring, and runtime integration.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::cursor::SetCursorStyle;
use crossterm::event::{Event, EventStream};
use datapack::config::{ConfigError, default_profiles_path, load_profiles};
use datapack::credential::{CredentialKey, KeyringStore, SecretStore, SecretString, StoreError};
use datapack::guard::{App, DEFAULT_IDLE_REVERT};
use datapack::registry::GearRegistry;
use datapack::session::{SessionContext, default_runtime_dir};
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

/// Configuration for launching the terminal front end.
#[derive(Clone, Debug)]
pub struct AppConfig {
    /// Which application binary is running (`Studio` or `Scout`).
    pub app: App,
    /// Optional override path to `connections.toml`.
    pub profiles_path: Option<PathBuf>,
    /// Optional override path to `settings.toml` (reserved for Phase 2d).
    pub settings_path: Option<PathBuf>,
    /// Optional override path to `keymap.toml` (reserved for Phase 2d).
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

fn build_session_context() -> SessionContext {
    let mut registry = GearRegistry::new();
    registry.register(Arc::new(gear_postgres::PostgresDriver));
    registry.register(Arc::new(gear_mysql::MySqlDriver));
    let runtime_dir = default_runtime_dir().unwrap_or_else(|| std::env::temp_dir().join("dbc-run"));

    SessionContext {
        registry,
        secrets: build_secret_store(),
        vault: None,
        idle_revert: DEFAULT_IDLE_REVERT,
        runtime_dir,
    }
}

fn load_initial_state(cfg: AppConfig) -> State {
    let AppConfig {
        app,
        profiles_path,
        settings_path: _,
        keymap_path: _,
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

    let mut state = State::new(profiles, app);
    state.connections.profiles_path = resolved_path;
    state.initial_connection = initial_connection;
    if let Some(err) = load_error {
        state.status.set_error(err);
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
    let mut state = load_initial_state(cfg);
    let runtime = Runtime::new(rt.handle().clone(), build_session_context(), app);

    terminal::install_panic_hook();
    let mut guard = TerminalGuard::enter()?;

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
}
