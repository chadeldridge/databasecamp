#![allow(clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use datagear::sql::SqlDialect;
use datagear::{AccessMode, DriverError, Endpoint, ExecOpts, StatementResult, TlsMode};
use datapack::config::{ConnectionProfile, CredentialRef, SshAuth, SshConfig};
use datapack::credential::{CredentialKey, MemoryStore, SecretStore, SecretString};
use datapack::guard::{App, ModeError, RunDenied};
use datapack::paths::project_dirs;
use datapack::registry::GearRegistry;
use datapack::script::{
    Approval, PreparedScript, ScriptError, load_script, parse_approvals, prepare,
};
use datapack::session::{ApprovalUsed, Session, SessionContext, SessionError, default_runtime_dir};
use support::fake_driver::{FakeDriver, FakeLog};

fn profile(db_guard: bool) -> ConnectionProfile {
    ConnectionProfile {
        name: "test".into(),
        driver: "fake".into(),
        host: Some("db.example".into()),
        port: None,
        database: Some("app".into()),
        user: Some("alice".into()),
        environment: None,
        default_mode: AccessMode::View,
        max_mode: AccessMode::Edit,
        db_guard,
        tls: TlsMode::VerifyFull,
        credential: CredentialRef::Keyring { key: "k1".into() },
        mode_credentials: BTreeMap::default(),
        ssh: None,
        history: true,
    }
}

fn setup_ctx() -> (SessionContext, FakeDriver, Arc<Mutex<FakeLog>>) {
    let (driver, log) = FakeDriver::new();
    let mut registry = GearRegistry::new();
    registry.register(Arc::new(driver.clone()));
    let secrets = Arc::new(MemoryStore::new());
    for (k, pw) in [("k1", "pw1"), ("k2", "pw2")] {
        secrets
            .set(&CredentialKey::new(k).unwrap(), &SecretString::from(pw))
            .unwrap();
    }
    let ctx = SessionContext {
        registry,
        secrets,
        vault: None,
        idle_revert: Duration::from_mins(1),
        runtime_dir: std::env::temp_dir().join("dbc-session-test"),
    };
    (ctx, driver, log)
}

#[tokio::test]
async fn open_view_applies_guard() {
    let (ctx, _, log) = setup_ctx();
    let mut s = Session::open(&ctx, profile(true), App::Studio, Instant::now())
        .await
        .unwrap();
    assert_eq!(s.profile().name, "test");
    assert_eq!(s.mode(), AccessMode::View);
    assert_eq!(s.dialect().id(), "postgres");
    assert_eq!(s.classify("SELECT 1").len(), 1);
    assert!(s.introspect().await.unwrap().schemas.is_empty());
    {
        let l = log.lock().unwrap();
        let tcp = Endpoint::Tcp {
            host: "db.example".into(),
            port: 1,
        };
        assert_eq!(l.connects.len(), 1);
        assert_eq!(l.connects[0].0.endpoint, tcp);
        assert_eq!(
            l.connects[0].0.tls_server_name.as_deref(),
            Some("db.example")
        );
        assert_eq!(l.connects[0].1.as_deref(), Some("pw1"));
        assert_eq!(l.guards, vec![true]);
    }
    s.close().await.unwrap();
    assert_eq!(log.lock().unwrap().closes, vec![1]);
}

#[tokio::test]
async fn open_without_db_guard_applies_none() {
    let (ctx, _, log) = setup_ctx();
    let s = Session::open(&ctx, profile(false), App::Studio, Instant::now())
        .await
        .unwrap();
    assert_eq!(log.lock().unwrap().connects.len(), 1);
    assert!(log.lock().unwrap().guards.is_empty());
    s.close().await.unwrap();
}

#[tokio::test]
async fn switch_to_edit_with_own_login_reconnects() {
    let (ctx, _, log) = setup_ctx();
    let mut p = profile(true);
    p.mode_credentials.insert(
        AccessMode::Edit,
        CredentialRef::Keyring { key: "k2".into() },
    );
    let t0 = Instant::now();

    let mut s = Session::open(&ctx, p, App::Studio, t0).await.unwrap();
    let canceller = s.canceller();
    assert!(s.needs_confirmation(AccessMode::Edit));
    s.switch_mode(AccessMode::Edit, t0 + Duration::from_secs(1))
        .await
        .unwrap();
    assert_eq!(s.mode(), AccessMode::Edit);
    {
        let l = log.lock().unwrap();
        assert_eq!(l.connects.len(), 2);
        assert_eq!(l.connects[0].1.as_deref(), Some("pw1"));
        assert_eq!(l.connects[1].1.as_deref(), Some("pw2"));
        assert_eq!(l.closes, vec![1]);
        assert_eq!(l.guards, vec![true]);
    }
    canceller.cancel().await.unwrap();
    assert_eq!(log.lock().unwrap().cancels, vec![2]);
    s.close().await.unwrap();
    assert_eq!(log.lock().unwrap().closes, vec![1, 2]);
}

#[tokio::test]
async fn leaving_view_clears_db_guard() {
    let (ctx, _, log) = setup_ctx();
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, profile(true), App::Studio, t0)
        .await
        .unwrap();
    s.switch_mode(AccessMode::Edit, t0 + Duration::from_secs(1))
        .await
        .unwrap();
    assert!(!s.needs_confirmation(AccessMode::View));
    s.switch_mode(AccessMode::View, t0 + Duration::from_secs(2))
        .await
        .unwrap();
    let l = log.lock().unwrap();
    assert_eq!(l.connects.len(), 1);
    assert_eq!(l.guards, vec![true, false, true]);
}

#[tokio::test]
async fn switch_above_ceiling_is_mode_error() {
    let (ctx, _, _) = setup_ctx();
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, profile(true), App::Studio, t0)
        .await
        .unwrap();
    let err = s
        .switch_mode(AccessMode::Manage, t0 + Duration::from_secs(1))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        SessionError::Mode(ModeError::AboveCeiling {
            requested: AccessMode::Manage,
            ceiling: AccessMode::Edit
        })
    ));
    assert_eq!(s.mode(), AccessMode::View);
}

#[tokio::test]
async fn scout_is_locked() {
    let (ctx, _, _) = setup_ctx();
    let mut p = profile(true);
    p.max_mode = AccessMode::Admin;
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, p, App::Scout, t0).await.unwrap();
    assert_eq!(s.mode(), AccessMode::View);
    let err = s
        .switch_mode(AccessMode::Edit, t0 + Duration::from_secs(1))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        SessionError::Mode(ModeError::Locked(AccessMode::View))
    ));
}

#[tokio::test]
async fn tick_reverts_after_idle() {
    let (ctx, _, log) = setup_ctx();
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, profile(true), App::Studio, t0)
        .await
        .unwrap();
    s.switch_mode(AccessMode::Edit, t0).await.unwrap();
    assert_eq!(s.tick(t0 + Duration::from_secs(59)).await.unwrap(), None);
    assert_eq!(s.mode(), AccessMode::Edit);
    assert_eq!(
        s.tick(t0 + Duration::from_mins(1)).await.unwrap(),
        Some(AccessMode::View)
    );
    assert_eq!(s.mode(), AccessMode::View);
    assert_eq!(log.lock().unwrap().guards, vec![true, false, true]);

    let t1 = t0 + Duration::from_secs(70);
    s.set_idle_revert(Duration::from_secs(10));
    s.switch_mode(AccessMode::Edit, t1).await.unwrap();
    assert_eq!(
        s.tick(t1 + Duration::from_secs(10)).await.unwrap(),
        Some(AccessMode::View)
    );
}

#[tokio::test]
async fn unknown_driver() {
    let (ctx, _, _) = setup_ctx();
    let mut p = profile(true);
    p.driver = "nope".into();
    let err = Session::open(&ctx, p, App::Studio, Instant::now())
        .await
        .unwrap_err();
    assert!(matches!(err, SessionError::UnknownDriver(ref id) if id == "nope"));
}

#[tokio::test]
async fn missing_host_is_config_error() {
    let (ctx, _, _) = setup_ctx();
    let mut p1 = profile(true);
    p1.host = None;
    let mut p2 = profile(true);
    p2.host = Some("   ".into());
    let mut p3 = profile(true);
    p3.host = Some("/tmp/db.sock".into());
    p3.ssh = Some(SshConfig {
        host: "bastion".into(),
        port: 22,
        user: "ops".into(),
        auth: SshAuth::Agent,
        known_hosts: None,
    });
    for p in [p1, p2, p3] {
        let err = Session::open(&ctx, p, App::Studio, Instant::now())
            .await
            .unwrap_err();
        assert!(matches!(err, SessionError::Config(_)), "{err:?}");
    }
}

#[tokio::test]
async fn gcp_credential_unsupported() {
    let (ctx, _, _) = setup_ctx();
    let mut p = profile(true);
    p.credential = CredentialRef::GcpAdc;
    let err = Session::open(&ctx, p, App::Studio, Instant::now())
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        SessionError::UnsupportedCredential("gcp-adc")
    ));
    let out = format!("{ctx:?} {err:?} {err}");
    assert!(!out.contains("pw1") && !out.contains("pw2"));
}

#[test]
fn default_runtime_dir_is_under_project_dirs() {
    let expected = project_dirs().map(|dirs| {
        dirs.runtime_dir()
            .map_or_else(|| dirs.cache_dir().join("run"), Path::to_path_buf)
    });
    assert_eq!(default_runtime_dir(), expected);
}

fn prep_pg(src: &str) -> PreparedScript {
    let d = SqlDialect::postgres();
    prepare(load_script(src, &d).unwrap(), &d).unwrap()
}

fn approval_for(fp: &datapack::script::Fingerprint) -> Vec<Approval> {
    let src = format!(
        "[[approval]]\nscript = \"s.sql\"\nfingerprint = \"{fp}\"\nmodes = [\"view\"]\nconnections = [\"test\"]\napproved_by = \"Pat\"\napproved_at = 2026-12-03T10:00:00Z\n"
    );
    parse_approvals(&src).unwrap().approvals
}

#[tokio::test]
async fn adhoc_denied_sends_nothing() {
    let (ctx, _, log) = setup_ctx();
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, profile(true), App::Studio, t0)
        .await
        .unwrap();
    let err = s
        .run_adhoc("DELETE FROM t", ExecOpts::default(), t0)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        SessionError::Denied(RunDenied::NotPermitted(_))
    ));
    assert!(log.lock().unwrap().executes.is_empty());
}

#[tokio::test]
async fn adhoc_sends_exact_text() {
    let (ctx, driver, log) = setup_ctx();
    driver.push_result(Ok(vec![StatementResult {
        columns: Vec::new(),
        rows: Vec::new(),
        rows_affected: None,
        truncated: false,
        total_rows: None,
    }]));
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, profile(true), App::Studio, t0)
        .await
        .unwrap();
    let sql = "SELECT /* keep exact */ 1";
    let out = s.run_adhoc(sql, ExecOpts::default(), t0).await.unwrap();
    assert_eq!(out.login_mode, AccessMode::View);
    assert!(out.approval.is_none());
    assert_eq!(out.statements.len(), 1);
    assert_eq!(out.results.len(), 1);
    assert_eq!(
        log.lock().unwrap().executes,
        vec![(sql.to_owned(), Vec::new())]
    );
}

#[tokio::test]
async fn comment_only_sends_nothing() {
    let (ctx, _, log) = setup_ctx();
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, profile(true), App::Studio, t0)
        .await
        .unwrap();
    let out = s
        .run_adhoc("  -- note\n/* block */ ", ExecOpts::default(), t0)
        .await
        .unwrap();
    assert!(out.results.is_empty());
    assert!(out.statements.is_empty());
    assert_eq!(out.login_mode, AccessMode::View);
    assert!(out.approval.is_none());
    assert!(log.lock().unwrap().executes.is_empty());
}

#[tokio::test]
async fn script_normal_run_uses_session_connection() {
    let (ctx, _, log) = setup_ctx();
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, profile(true), App::Studio, t0)
        .await
        .unwrap();
    let prep = prep_pg(
        "-- dbc:script\n-- name = \"q\"\n-- [vars.N]\n-- type = \"integer\"\nSELECT {{N}}\n",
    );
    let inputs = BTreeMap::from([("N".into(), SecretString::from("42"))]);
    let out = s
        .run_script(&prep, &inputs, &[], ExecOpts::default(), t0)
        .await
        .unwrap();
    assert_eq!(out.login_mode, AccessMode::View);
    assert!(out.approval.is_none());
    let l = log.lock().unwrap();
    assert_eq!(l.connects.len(), 1);
    assert!(l.closes.is_empty());
    assert_eq!(
        l.executes,
        vec![("SELECT $1\n".to_owned(), vec!["42".to_owned()])]
    );
}

#[tokio::test]
async fn approved_run_uses_short_lived_admin_login() {
    let (ctx, _, log) = setup_ctx();
    let mut p = profile(true);
    p.max_mode = AccessMode::Admin;
    p.mode_credentials.insert(
        AccessMode::Admin,
        CredentialRef::Keyring { key: "k2".into() },
    );
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, p, App::Studio, t0).await.unwrap();
    let prep = prep_pg("DROP TABLE t");
    let approvals = approval_for(prep.fingerprint());
    let out = s
        .run_script(&prep, &BTreeMap::new(), &approvals, ExecOpts::default(), t0)
        .await
        .unwrap();
    assert_eq!(s.mode(), AccessMode::View);
    assert_eq!(out.login_mode, AccessMode::Admin);
    assert_eq!(
        out.approval,
        Some(ApprovalUsed {
            fingerprint: prep.fingerprint().clone(),
            approved_by: "Pat".into(),
            verified: true,
        })
    );
    let l = log.lock().unwrap();
    assert_eq!(l.connects.len(), 2);
    assert_eq!(l.connects[1].1.as_deref(), Some("pw2"));
    assert_eq!(l.guards, vec![true]);
    assert_eq!(l.closes, vec![2]);
}

#[tokio::test]
async fn scout_approved_unknown_runs_with_view_login() {
    let (ctx, _, log) = setup_ctx();
    let mut p = profile(true);
    p.max_mode = AccessMode::Admin;
    p.mode_credentials.insert(
        AccessMode::Admin,
        CredentialRef::Keyring { key: "k2".into() },
    );
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, p, App::Scout, t0).await.unwrap();
    let prep = prep_pg("SELECT pg_advisory_lock(1)");
    let approvals = approval_for(prep.fingerprint());
    let out = s
        .run_script(&prep, &BTreeMap::new(), &approvals, ExecOpts::default(), t0)
        .await
        .unwrap();
    assert_eq!(out.login_mode, AccessMode::View);
    assert_eq!(out.approval.as_ref().map(|a| a.verified), Some(false));
    let l = log.lock().unwrap();
    assert_eq!(l.connects.len(), 2);
    assert_eq!(l.connects[1].1.as_deref(), Some("pw1"));
    assert_eq!(l.guards, vec![true, true]);
    assert_eq!(l.closes, vec![2]);
}

#[tokio::test]
async fn cancel_reaches_short_lived_run() {
    let (ctx, driver, log) = setup_ctx();
    let mut p = profile(true);
    p.max_mode = AccessMode::Admin;
    p.mode_credentials.insert(
        AccessMode::Admin,
        CredentialRef::Keyring { key: "k2".into() },
    );
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, p, App::Studio, t0).await.unwrap();
    let canceller = s.canceller();
    let prep = prep_pg("DROP TABLE t");
    let approvals = approval_for(prep.fingerprint());
    driver.set_block_until_cancelled(true);

    let inputs = BTreeMap::new();
    let (res, ()) = tokio::join!(
        s.run_script(&prep, &inputs, &approvals, ExecOpts::default(), t0),
        async {
            while log.lock().unwrap().executes.is_empty() {
                tokio::task::yield_now().await;
            }
            canceller.cancel().await.unwrap();
        }
    );
    assert!(matches!(
        res,
        Err(SessionError::Driver(DriverError::Cancelled))
    ));
    assert_eq!(log.lock().unwrap().cancels, vec![2]);
    assert_eq!(log.lock().unwrap().closes, vec![2]);
    canceller.cancel().await.unwrap();
    assert_eq!(log.lock().unwrap().cancels, vec![2, 1]);
}

#[tokio::test]
async fn script_for_other_dialect_rejected() {
    let (ctx, _, _) = setup_ctx();
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, profile(true), App::Studio, t0)
        .await
        .unwrap();
    let mysql = SqlDialect::mysql();
    let prep = prepare(load_script("SELECT 1", &mysql).unwrap(), &mysql).unwrap();
    let err = s
        .run_script(&prep, &BTreeMap::new(), &[], ExecOpts::default(), t0)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        SessionError::Script(ScriptError::DialectMismatch { ref expected, ref found })
            if expected == "postgres" && found == "mysql"
    ));
}

#[tokio::test]
async fn outcome_and_errors_never_leak_secrets() {
    let (ctx, _, _) = setup_ctx();
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, profile(true), App::Studio, t0)
        .await
        .unwrap();
    let prep = prep_pg(
        "-- dbc:script\n-- name = \"sec\"\n-- [vars.TOKEN]\n-- type = \"text\"\n-- secret = true\nSELECT {{TOKEN}}\n",
    );
    let inputs = BTreeMap::from([("TOKEN".into(), SecretString::from("s3cr3t-param"))]);
    let out = s
        .run_script(&prep, &inputs, &[], ExecOpts::default(), t0)
        .await
        .unwrap();
    assert!(!format!("{out:?}").contains("s3cr3t-param"));
    let err = s
        .run_script(&prep, &BTreeMap::new(), &[], ExecOpts::default(), t0)
        .await
        .unwrap_err();
    let err_txt = format!("{err:?} {err}");
    assert!(!err_txt.contains("s3cr3t-param") && !err_txt.contains("pw1"));
}
