mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use datagear::{
    AccessMode, Column, DriverError, ExecOpts, SchemaNode, SchemaTree, StatementResult, TlsMode,
    Value,
};
use datapack::config::{ConnectionProfile, CredentialRef};
use datapack::credential::{CredentialKey, MemoryStore, SecretStore, SecretString};
use datapack::guard::App;
use datapack::registry::GearRegistry;
use datapack::session::SessionContext;
use dbc_app::{ConnInfo, Effect, Message, ModeChangeReason, Runtime};
use support::fake_driver::{FakeDriver, FakeLog};
use tokio::sync::mpsc;

const TIMEOUT: Duration = Duration::from_secs(2);

fn profile(name: &str) -> ConnectionProfile {
    ConnectionProfile {
        name: name.to_owned(),
        driver: "fake".to_owned(),
        host: Some("db.example".to_owned()),
        port: None,
        database: Some("app".to_owned()),
        user: Some("alice".to_owned()),
        environment: Some("dev".to_owned()),
        default_mode: AccessMode::View,
        max_mode: AccessMode::Edit,
        db_guard: true,
        tls: TlsMode::VerifyFull,
        credential: CredentialRef::None,
        mode_credentials: BTreeMap::new(),
        ssh: None,
        history: true,
    }
}

fn setup(
    idle_revert: Duration,
    secrets: Arc<MemoryStore>,
) -> (Runtime, FakeDriver, Arc<Mutex<FakeLog>>) {
    let (driver, log) = FakeDriver::new();
    let mut registry = GearRegistry::new();
    registry.register(Arc::new(driver.clone()));
    let ctx = SessionContext {
        registry,
        secrets,
        vault: None,
        idle_revert,
        runtime_dir: std::env::temp_dir().join("dbc-app-runtime-test"),
    };
    let rt = Runtime::new(tokio::runtime::Handle::current(), ctx, App::Studio);
    (rt, driver, log)
}

async fn recv_msg(rx: &mut mpsc::UnboundedReceiver<Message>) -> Message {
    tokio::time::timeout(TIMEOUT, rx.recv())
        .await
        .expect("timed out waiting for runtime message")
        .expect("runtime channel closed unexpectedly")
}

async fn connect(
    rt: &Runtime,
    tx: &mpsc::UnboundedSender<Message>,
    rx: &mut mpsc::UnboundedReceiver<Message>,
    p: ConnectionProfile,
) -> ConnInfo {
    rt.spawn(Effect::Connect { profile: p }, tx.clone());
    match recv_msg(rx).await {
        Message::Connected(info) => info,
        other => panic!("expected Connected, got {other:?}"),
    }
}

async fn switch_mode(
    rt: &Runtime,
    tx: &mpsc::UnboundedSender<Message>,
    rx: &mut mpsc::UnboundedReceiver<Message>,
    to: AccessMode,
) {
    rt.spawn(Effect::SwitchMode { to }, tx.clone());
    assert!(matches!(
        recv_msg(rx).await,
        Message::ModeChanged { mode, reason: ModeChangeReason::User } if mode == to
    ));
}

fn spawn_adhoc(rt: &Runtime, tx: &mpsc::UnboundedSender<Message>, sql: &str) {
    rt.spawn(
        Effect::RunAdhoc {
            text: sql.to_owned(),
            opts: ExecOpts::default(),
        },
        tx.clone(),
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connect_emits_connected_with_driver_and_max_mode() {
    let (rt, driver, log) = setup(Duration::from_mins(1), Arc::new(MemoryStore::new()));
    driver.set_schema(SchemaTree {
        schemas: vec![SchemaNode {
            name: "public".to_owned(),
            tables: Vec::new(),
        }],
    });
    let (tx, mut rx) = mpsc::unbounded_channel();

    let info = connect(&rt, &tx, &mut rx, profile("dev")).await;
    assert_eq!(info.profile, "dev");
    assert_eq!(info.driver, "fake");
    assert_eq!(info.environment.as_deref(), Some("dev"));
    assert_eq!(info.mode, AccessMode::View);
    assert_eq!(info.max_mode, AccessMode::Edit);
    assert_eq!(
        rt.dialect().as_deref().map(datagear::Dialect::id),
        Some("postgres")
    );

    rt.spawn(Effect::LoadSchema, tx.clone());
    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::SchemaLoaded(ref tree) if tree.schemas.len() == 1 && tree.schemas[0].name == "public"
    ));

    let info2 = connect(&rt, &tx, &mut rx, profile("dev-2")).await;
    assert_eq!(info2.profile, "dev-2");
    assert_eq!(log.lock().expect("log lock").closes, vec![1]);

    rt.spawn(Effect::Disconnect, tx);
    assert!(matches!(recv_msg(&mut rx).await, Message::Disconnected));
    assert!(rt.dialect().is_none());
    assert_eq!(log.lock().expect("log lock").closes, vec![1, 2]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connect_auth_failure_redacts_secret_from_memory_store() {
    let secret_value = "s3cr3t-runtime-pw-42";
    let store = Arc::new(MemoryStore::new());
    store
        .set(
            &CredentialKey::new("db-key").expect("valid credential key"),
            &SecretString::from(secret_value),
        )
        .expect("store secret");

    let (rt, driver, _) = setup(Duration::from_mins(1), store);
    driver.push_connect_error(DriverError::Auth("password authentication failed".into()));

    let mut p = profile("prod");
    p.credential = CredentialRef::Keyring {
        key: "db-key".to_owned(),
    };

    let (tx, mut rx) = mpsc::unbounded_channel();
    rt.spawn(Effect::Connect { profile: p }, tx);

    let Message::ConnectFailed(err) = recv_msg(&mut rx).await else {
        panic!("expected ConnectFailed");
    };
    assert!(err.contains("password authentication failed"), "{err}");
    assert!(!err.contains(secret_value), "secret leaked in error: {err}");
    assert!(!format!("{rt:?}").contains(secret_value));
    assert!(rt.dialect().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_adhoc_select_emits_run_finished() {
    let (rt, driver, log) = setup(Duration::from_mins(1), Arc::new(MemoryStore::new()));
    driver.push_result(Ok(vec![StatementResult {
        columns: vec![Column {
            name: "n".to_owned(),
            type_name: Some("int4".to_owned()),
        }],
        rows: vec![vec![Value::Int(1)]],
        rows_affected: None,
        truncated: false,
        total_rows: None,
    }]));

    let (tx, mut rx) = mpsc::unbounded_channel();
    connect(&rt, &tx, &mut rx, profile("dev")).await;
    spawn_adhoc(&rt, &tx, "SELECT 1");

    let Message::RunFinished(outcome) = recv_msg(&mut rx).await else {
        panic!("expected RunFinished");
    };
    assert_eq!(outcome.login_mode, AccessMode::View);
    assert_eq!(outcome.results[0].rows, vec![vec![Value::Int(1)]]);
    assert_eq!(
        log.lock().expect("log lock").executes,
        vec!["SELECT 1".to_owned()]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_adhoc_delete_in_view_denied() {
    let (rt, _, log) = setup(Duration::from_mins(1), Arc::new(MemoryStore::new()));
    let (tx, mut rx) = mpsc::unbounded_channel();
    connect(&rt, &tx, &mut rx, profile("dev")).await;
    spawn_adhoc(&rt, &tx, "DELETE FROM t");

    let Message::RunFailed(err) = recv_msg(&mut rx).await else {
        panic!("expected RunFailed");
    };
    assert!(err.contains("VIEW mode does not permit"), "{err}");
    assert!(log.lock().expect("log lock").executes.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_while_executing_reaches_canceller_and_emits_cancelled() {
    let (rt, driver, log) = setup(Duration::from_mins(1), Arc::new(MemoryStore::new()));
    driver.set_block_until_cancelled(true);
    let (tx, mut rx) = mpsc::unbounded_channel();
    connect(&rt, &tx, &mut rx, profile("dev")).await;

    spawn_adhoc(&rt, &tx, "SELECT pg_sleep(60)");
    driver.wait_for_execute(1).await;

    // Cancel must reach the canceller without waiting on the session mutex.
    rt.spawn(Effect::Cancel, tx);

    let Message::RunFailed(err) = recv_msg(&mut rx).await else {
        panic!("expected RunFailed");
    };
    assert!(err.to_ascii_lowercase().contains("cancelled"), "{err}");
    assert_eq!(log.lock().expect("log lock").cancels, vec![1]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_adhoc_when_disconnected_emits_not_connected() {
    let (rt, _, _) = setup(Duration::from_mins(1), Arc::new(MemoryStore::new()));
    let (tx, mut rx) = mpsc::unbounded_channel();

    spawn_adhoc(&rt, &tx, "SELECT 1");
    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::RunFailed(ref err) if err == "not connected"
    ));

    rt.spawn(
        Effect::SwitchMode {
            to: AccessMode::Edit,
        },
        tx.clone(),
    );
    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::ModeFailed(ref err) if err == "not connected"
    ));

    rt.spawn(Effect::LoadSchema, tx);
    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::SchemaFailed(ref err) if err == "not connected"
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tick_after_idle_revert_emits_mode_changed() {
    let (rt, _, _) = setup(Duration::from_millis(20), Arc::new(MemoryStore::new()));
    let (tx, mut rx) = mpsc::unbounded_channel();
    connect(&rt, &tx, &mut rx, profile("dev")).await;
    switch_mode(&rt, &tx, &mut rx, AccessMode::Edit).await;

    tokio::time::sleep(Duration::from_millis(40)).await;
    rt.spawn(Effect::Tick, tx);

    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::ModeChanged {
            mode: AccessMode::View,
            reason: ModeChangeReason::IdleRevert,
        }
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_after_idle_expiry_emits_mode_changed() {
    let (rt, _, log) = setup(Duration::from_millis(20), Arc::new(MemoryStore::new()));
    let (tx, mut rx) = mpsc::unbounded_channel();
    connect(&rt, &tx, &mut rx, profile("dev")).await;

    // Idle expiry before a denied statement emits ModeChanged before RunFailed.
    switch_mode(&rt, &tx, &mut rx, AccessMode::Edit).await;
    tokio::time::sleep(Duration::from_millis(40)).await;
    spawn_adhoc(&rt, &tx, "DELETE FROM t");
    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::ModeChanged {
            mode: AccessMode::View,
            reason: ModeChangeReason::IdleRevert,
        }
    ));
    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::RunFailed(ref err) if err.contains("VIEW mode does not permit")
    ));

    // Idle expiry before an allowed statement emits ModeChanged before RunFinished.
    rt.spawn(Effect::SetIdleRevert(Duration::from_millis(20)), tx.clone());
    switch_mode(&rt, &tx, &mut rx, AccessMode::Edit).await;
    tokio::time::sleep(Duration::from_millis(40)).await;
    spawn_adhoc(&rt, &tx, "SELECT 1");
    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::ModeChanged {
            mode: AccessMode::View,
            reason: ModeChangeReason::IdleRevert,
        }
    ));
    assert!(matches!(recv_msg(&mut rx).await, Message::RunFinished(_)));

    // Quit closes the active session without emitting a message.
    rt.spawn(Effect::Quit, tx);
    tokio::time::timeout(TIMEOUT, async {
        while log.lock().expect("log lock").closes.is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("quit should close the session");
    assert!(rx.try_recv().is_err());
    assert!(rt.dialect().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn open_file_reads_contents_and_reports_missing_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let existing = dir.path().join("query.sql");
    std::fs::write(&existing, "SELECT 42;").expect("write sql file");
    let missing = dir.path().join("missing.sql");

    let (rt, _, _) = setup(Duration::from_mins(1), Arc::new(MemoryStore::new()));
    let (tx, mut rx) = mpsc::unbounded_channel();

    rt.spawn(Effect::OpenFile(existing.clone()), tx.clone());
    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::FileOpened { path, text } if path == existing && text == "SELECT 42;"
    ));

    rt.spawn(Effect::OpenFile(missing.clone()), tx);
    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::FileError { path, error }
            if path == missing && error.contains("missing.sql") && !error.contains("SELECT 42")
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refuses_overwrite_without_bang() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("out.csv");
    std::fs::write(&target, "keep me\n").expect("seed file");

    let (rt, _, _) = setup(Duration::from_mins(1), Arc::new(MemoryStore::new()));
    let (tx, mut rx) = mpsc::unbounded_channel();

    rt.spawn(
        Effect::WriteExport {
            path: target.clone(),
            contents: "a\n1\n".to_owned(),
            overwrite: false,
        },
        tx.clone(),
    );
    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::ExportFailed { path, error }
            if path == target && error == "file exists; use :export! to overwrite"
    ));
    assert_eq!(std::fs::read_to_string(&target).expect("read"), "keep me\n");

    rt.spawn(
        Effect::WriteExport {
            path: target.clone(),
            contents: "a\n\"l1\nl2\"\n".to_owned(),
            overwrite: true,
        },
        tx,
    );
    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::ExportDone { path, rows } if path == target && rows == 1
    ));
    assert_eq!(
        std::fs::read_to_string(&target).expect("read"),
        "a\n\"l1\nl2\"\n"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn export_is_private() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("private.csv");

    let (rt, _, _) = setup(Duration::from_mins(1), Arc::new(MemoryStore::new()));
    let (tx, mut rx) = mpsc::unbounded_channel();

    rt.spawn(
        Effect::WriteExport {
            path: target.clone(),
            contents: "id\n1\n".to_owned(),
            overwrite: false,
        },
        tx,
    );
    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::ExportDone { path, rows } if path == target && rows == 1
    ));
    let mode = std::fs::metadata(&target)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn runtime_lists_dir_with_slashes() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join("a")).expect("create subdir");
    std::fs::write(dir.path().join("b.sql"), "SELECT 1;").expect("write file");
    let prefix = format!("{}/", dir.path().display());
    let expected = vec![format!("{prefix}a/"), format!("{prefix}b.sql")];

    let (rt, _, _) = setup(Duration::from_mins(1), Arc::new(MemoryStore::new()));
    let (tx, mut rx) = mpsc::unbounded_channel();

    rt.spawn(
        Effect::CompletePath {
            prefix: prefix.clone(),
        },
        tx.clone(),
    );
    assert!(matches!(
        recv_msg(&mut rx).await,
        Message::PathCompletions { prefix: p, entries } if p == prefix && entries == expected
    ));

    let many_dir = tempfile::tempdir().expect("many tempdir");
    for i in 0..210 {
        std::fs::write(many_dir.path().join(format!("f{i:03}.sql")), "").expect("write f");
    }
    let many_prefix = format!("{}/", many_dir.path().display());
    rt.spawn(
        Effect::CompletePath {
            prefix: many_prefix.clone(),
        },
        tx,
    );
    match recv_msg(&mut rx).await {
        Message::PathCompletions { prefix: p, entries } => {
            assert_eq!(p, many_prefix);
            assert_eq!(entries.len(), 200);
        }
        other => panic!("expected PathCompletions, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn save_settings_writes_atomically_and_private() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("nested").join("settings.toml");

    let (rt, _, _) = setup(Duration::from_mins(1), Arc::new(MemoryStore::new()));
    let rt = rt.with_settings_path(Some(target.clone()));
    let (tx, mut rx) = mpsc::unbounded_channel();

    let settings = dbc_app::settings::Settings {
        max_rows: 123,
        idle_revert_minutes: 45,
        vim_mode: false,
        ..dbc_app::settings::Settings::default()
    };
    rt.spawn(Effect::SaveSettings(settings.clone()), tx);

    tokio::time::timeout(TIMEOUT, async {
        while !target.exists() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("settings file should be written");

    let raw = std::fs::read_to_string(&target).expect("read settings");
    let parsed = dbc_app::settings::parse_settings(&raw, "settings.toml").expect("parse saved");
    assert_eq!(parsed, settings);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&target)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
    assert!(rx.try_recv().is_err());
    let leftovers: Vec<_> = std::fs::read_dir(target.parent().expect("parent"))
        .expect("read dir")
        .flatten()
        .collect();
    assert_eq!(leftovers.len(), 1, "temp file should be renamed away");
}
