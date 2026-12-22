use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crossterm::event::{
    Event, KeyCode as CtKeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers,
};
use datagear::sql::SqlDialect;
use datagear::{
    AccessMode, Canceller, ConnectConfig, Connection, Credentials, Dialect, Driver, DriverError,
    Endpoint, ExecRequest, GuardSupport, SchemaTree, StatementResult, TlsMode,
};
use datapack::config::{ConnectionProfile, CredentialRef};
use datapack::credential::MemoryStore;
use datapack::guard::{App, DEFAULT_IDLE_REVERT};
use datapack::registry::GearRegistry;
use datapack::session::SessionContext;
use dbc_app::input::{Key, KeyCode};
use dbc_app::{Focus, Runtime, State};
use dbc_tui::{init_logging, map_key, run::run_with_events};
use futures_util::stream;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tokio::sync::Notify;

fn key_ev(code: CtKeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

#[test]
fn map_key_chords_and_normalization() {
    let cs = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
    let ctrl = KeyModifiers::CONTROL;
    let cases = [
        (CtKeyCode::Char('p'), cs, "ctrl-shift-p"),
        (CtKeyCode::Char('P'), cs, "ctrl-shift-p"),
        (CtKeyCode::Char('t'), cs, "ctrl-shift-t"),
        (CtKeyCode::Enter, ctrl, "ctrl-enter"),
        (CtKeyCode::Tab, ctrl, "ctrl-tab"),
        (CtKeyCode::BackTab, ctrl, "ctrl-shift-tab"),
        (CtKeyCode::BackTab, cs, "ctrl-shift-tab"),
        (CtKeyCode::PageDown, ctrl, "ctrl-pagedown"),
        (CtKeyCode::F(5), KeyModifiers::NONE, "f5"),
    ];
    for (code, mods, expected) in cases {
        let want = Key::parse(expected).expect("valid key spec");
        assert_eq!(map_key(key_ev(code, mods)), Some(want), "{expected}");
    }

    for mods in [KeyModifiers::SHIFT, KeyModifiers::NONE] {
        let mapped = map_key(key_ev(CtKeyCode::BackTab, mods)).expect("backtab");
        assert_eq!(mapped, Key::plain(KeyCode::BackTab));
        assert!(!mapped.mods.shift);
    }

    let release = KeyEvent {
        code: CtKeyCode::Char('a'),
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Release,
        state: KeyEventState::NONE,
    };
    assert_eq!(map_key(release), None);

    let repeat = KeyEvent {
        code: CtKeyCode::Down,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Repeat,
        state: KeyEventState::NONE,
    };
    assert_eq!(map_key(repeat), Some(Key::plain(KeyCode::Down)));
    assert_eq!(
        map_key(key_ev(CtKeyCode::CapsLock, KeyModifiers::NONE)),
        None
    );
}

#[test]
fn ctrl_shift_p_maps_with_and_without_enhancement() {
    let cs = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
    assert_eq!(
        map_key(key_ev(CtKeyCode::Char('P'), cs)),
        Some(Key::parse("ctrl-shift-p").expect("valid key spec"))
    );
    assert_eq!(
        map_key(key_ev(CtKeyCode::Char('p'), KeyModifiers::CONTROL)),
        Some(Key::parse("ctrl-p").expect("valid key spec"))
    );
}

#[derive(Clone)]
struct FakeDriver {
    connects: Arc<Mutex<Vec<ConnectConfig>>>,
    connected: Arc<Notify>,
}

impl FakeDriver {
    fn new() -> Self {
        Self {
            connects: Arc::new(Mutex::new(Vec::new())),
            connected: Arc::new(Notify::new()),
        }
    }

    async fn wait_for_connect(&self, expected: usize) {
        loop {
            let notified = self.connected.notified();
            if self
                .connects
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len()
                >= expected
            {
                return;
            }
            notified.await;
        }
    }
}

struct FakeConn;

#[async_trait::async_trait]
impl Canceller for FakeConn {
    async fn cancel(&self) -> Result<(), DriverError> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl Connection for FakeConn {
    async fn execute(&mut self, _: ExecRequest<'_>) -> Result<Vec<StatementResult>, DriverError> {
        Ok(Vec::new())
    }
    fn canceller(&self) -> Arc<dyn Canceller> {
        Arc::new(Self)
    }
    async fn apply_guard(&mut self, _: bool) -> Result<GuardSupport, DriverError> {
        Ok(GuardSupport::Enforced)
    }
    async fn introspect(&mut self) -> Result<SchemaTree, DriverError> {
        Ok(SchemaTree { schemas: vec![] })
    }
    async fn close(self: Box<Self>) -> Result<(), DriverError> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl Driver for FakeDriver {
    fn id(&self) -> &'static str {
        "fake"
    }
    fn dialect(&self) -> Arc<dyn Dialect> {
        Arc::new(SqlDialect::postgres())
    }
    fn default_port(&self) -> u16 {
        5432
    }
    async fn connect(
        &self,
        cfg: &ConnectConfig,
        _: &Credentials,
    ) -> Result<Box<dyn Connection>, DriverError> {
        self.connects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(cfg.clone());
        self.connected.notify_waiters();
        Ok(Box::new(FakeConn))
    }
}

fn profile(name: &str, host: &str, db: &str) -> ConnectionProfile {
    ConnectionProfile {
        name: name.to_owned(),
        driver: "fake".to_owned(),
        host: Some(host.to_owned()),
        port: Some(5432),
        database: Some(db.to_owned()),
        user: Some("alice".to_owned()),
        environment: None,
        default_mode: AccessMode::View,
        max_mode: AccessMode::View,
        db_guard: true,
        tls: TlsMode::Disabled,
        credential: CredentialRef::None,
        mode_credentials: BTreeMap::new(),
        ssh: None,
        history: true,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn loop_driver_connects_second_profile_and_quits() {
    let driver = FakeDriver::new();
    let mut registry = GearRegistry::new();
    registry.register(Arc::new(driver.clone()));
    let tmp = tempfile::tempdir().expect("tempdir");

    let ctx = SessionContext {
        registry,
        secrets: Arc::new(MemoryStore::new()),
        vault: None,
        idle_revert: DEFAULT_IDLE_REVERT,
        runtime_dir: tmp.path().to_path_buf(),
    };
    let runtime = Runtime::new(tokio::runtime::Handle::current(), ctx, App::Studio);
    let profiles = vec![
        profile("first", "first.local", "first_db"),
        profile("second", "second.local", "second_db"),
    ];
    let mut state = State::new(profiles, App::Studio);
    state.focus = Focus::Editor;

    let mut terminal = Terminal::new(TestBackend::new(100, 30)).expect("test terminal");
    let events: Vec<io::Result<Event>> = vec![
        Ok(Event::Key(key_ev(CtKeyCode::F(1), KeyModifiers::NONE))),
        Ok(Event::Key(key_ev(CtKeyCode::Down, KeyModifiers::NONE))),
        Ok(Event::Key(key_ev(CtKeyCode::Enter, KeyModifiers::NONE))),
        Ok(Event::Resize(80, 24)),
        Ok(Event::Key(key_ev(
            CtKeyCode::Char('q'),
            KeyModifiers::CONTROL,
        ))),
    ];

    run_with_events(&mut terminal, &mut state, &runtime, stream::iter(events))
        .await
        .expect("event loop should exit cleanly");

    assert!(state.quit, "Ctrl+q must set state.quit");
    tokio::time::timeout(Duration::from_secs(2), driver.wait_for_connect(1))
        .await
        .expect("connect attempt for second profile must run");

    let connects = driver
        .connects
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    assert_eq!(connects.len(), 1);
    assert_eq!(connects[0].database.as_deref(), Some("second_db"));
    assert_eq!(
        connects[0].endpoint,
        Endpoint::Tcp {
            host: "second.local".to_owned(),
            port: 5432,
        }
    );
}

#[test]
fn init_logging_creates_file_and_records_events() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let log_dir = tmp.path().join("logs");
    let guard = init_logging(&log_dir).expect("init_logging should succeed");

    tracing::info!(marker = "event_loop_log_test", "tracing to file");
    drop(guard);

    let contents = std::fs::read_to_string(log_dir.join("dbc.log")).expect("read dbc.log");
    assert!(
        contents.contains("tracing to file") && contents.contains("event_loop_log_test"),
        "expected tracing event in dbc.log, got: {contents}"
    );
}
