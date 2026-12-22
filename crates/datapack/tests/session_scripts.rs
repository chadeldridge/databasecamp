#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

use std::{
    collections::BTreeMap,
    fs,
    sync::Arc,
    time::{Duration, Instant},
};

use datagear::{AccessMode, ExecOpts, Value, sql::SqlDialect};
use datapack::config::ConnectionProfile;
use datapack::credential::{CredentialKey, MemoryStore, SecretStore, SecretString};
use datapack::guard::{App, RunDenied};
use datapack::registry::GearRegistry;
use datapack::script::{
    LibraryKind, LibraryRef, TrustState, TrustStore, all_effective_approvals, load_library,
    load_script, prepare,
};
use datapack::session::{Session, SessionContext, SessionError};
use gear_postgres::PostgresDriver;
use testcontainers::{ImageExt, runners::AsyncRunner};
use testcontainers_modules::postgres::Postgres;

#[tokio::test]
async fn approvals_reread_at_run_time() {
    let pg = Postgres::default()
        .with_tag("16-alpine")
        .start()
        .await
        .unwrap();
    let host = pg.get_host().await.unwrap().to_string();
    let port = pg.get_host_port_ipv4(5432).await.unwrap();
    let mut registry = GearRegistry::new();
    registry.register(Arc::new(PostgresDriver));
    let secrets = Arc::new(MemoryStore::new());
    let key = CredentialKey::new("pg").unwrap();
    secrets.set(&key, &SecretString::from("postgres")).unwrap();
    let ctx = SessionContext {
        registry,
        secrets,
        vault: None,
        idle_revert: Duration::from_mins(15),
        runtime_dir: std::env::temp_dir().join("dbc-session-scripts-integ"),
    };
    let toml_cfg = format!(
        "name = \"pg\"\ndriver = \"postgres\"\nhost = \"{host}\"\nport = {port}\n\
         database = \"postgres\"\nuser = \"postgres\"\ndefault_mode = \"view\"\n\
         max_mode = \"admin\"\ntls = \"disabled\"\n\
         credential = {{ kind = \"keyring\", key = \"pg\" }}\n"
    );
    let profile: ConnectionProfile = toml::from_str(&toml_cfg).unwrap();

    let (t0, opts) = (Instant::now(), ExecOpts::default());
    let mut s = Session::open(&ctx, profile, App::Studio, t0).await.unwrap();
    s.switch_mode(AccessMode::Admin, t0).await.unwrap();
    let setup = "CREATE TABLE items (id int); INSERT INTO items VALUES (1);";
    s.run_adhoc(setup, opts, t0).await.unwrap();
    s.switch_mode(AccessMode::View, t0).await.unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("team");
    fs::create_dir(&dir).unwrap();
    let sql = "-- dbc:script\n-- name = \"del\"\nDELETE FROM items WHERE id = 1;\n";
    fs::write(dir.join("del.sql"), sql).unwrap();
    let d = SqlDialect::postgres();
    let prep = prepare(load_script(sql, &d).unwrap(), &d).unwrap();
    let appr_path = dir.join("approvals.toml");
    let appr = format!(
        "[[approval]]\nscript = \"del.sql\"\nfingerprint = \"{}\"\nmodes = [\"view\"]\n\
         connections = [\"pg\"]\napproved_by = \"Pat\"\napproved_at = 2026-12-10T00:00:00Z\n",
        prep.fingerprint()
    );
    fs::write(&appr_path, &appr).unwrap();
    let trust_path = tmp.path().join("trust.toml");
    let mut trust = TrustStore::open(&trust_path, None).unwrap();
    trust.trust(&dir, &appr).unwrap();
    let lib = LibraryRef {
        label: "team".into(),
        dir,
        kind: LibraryKind::Shared,
    };
    assert_eq!(
        all_effective_approvals(&[load_library(&lib, &trust)]).len(),
        1
    );

    // Edit approvals.toml after load; re-reading at run time marks it Changed.
    fs::write(&appr_path, format!("{appr}# edited\n")).unwrap();
    let reloaded = load_library(&lib, &TrustStore::open(&trust_path, None).unwrap());
    assert!(matches!(reloaded.trust, TrustState::Changed { .. }));
    let approvals = all_effective_approvals(&[reloaded]);
    assert!(approvals.is_empty());

    let err = s
        .run_script(&prep, &BTreeMap::new(), &approvals, opts, t0)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        SessionError::Denied(RunDenied::NotPermitted(_))
    ));
    let out = s
        .run_adhoc("SELECT count(*)::text FROM items", opts, t0)
        .await
        .unwrap();
    assert_eq!(out.results[0].rows, vec![vec![Value::Text("1".into())]]);
    s.close().await.unwrap();
    drop(pg);
}
