use std::{path::PathBuf, sync::Arc, time::Duration, time::Instant};

use datagear::{AccessMode::View, Classified, StatementKind::DataWrite, sql::SqlDialect};
use datapack::{credential::MemoryStore, guard::App, registry::GearRegistry, script::*};
use dbc_app::{command::*, editor::*, input::*, *};

const SQL: &str = "DELETE FROM sessions WHERE id = 1;";
fn send(s: &mut State, m: Message) -> Vec<Effect> {
    update(s, m, Instant::now())
}
fn k(s: &mut State, c: KeyCode) -> Vec<Effect> {
    send(s, Message::Key(Key::plain(c)))
}
fn msg(s: &State) -> Option<(Level, &str)> {
    s.status
        .message
        .as_ref()
        .map(|m| (m.level, m.text.as_str()))
}
fn setup(shared: bool, dir: &str, focus: ApproveField) -> (State, ApproveState) {
    let mut s = State::new(vec![], App::Studio);
    let (profile, driver, mode) = ("prod".into(), "postgres".into(), View);
    let (environment, max_mode) = (Some("prod".into()), datagear::AccessMode::Admin);
    s.conn = Conn::Connected(ConnInfo {
        profile,
        driver,
        environment,
        mode,
        max_mode,
    });
    let (lbl, kind, trust) = if shared {
        ("team", LibraryKind::Shared, TrustState::Trusted)
    } else {
        ("personal", LibraryKind::Personal, TrustState::Personal)
    };
    let (path, id) = (PathBuf::from(format!("{dir}/c.sql")), format!("{lbl}/c"));
    let sc = LibraryScript {
        id: id.clone(),
        path: path.clone(),
        file: Ok(parse_script(SQL).expect("s")),
    };
    let lib = LibraryRef {
        label: lbl.into(),
        dir: dir.into(),
        kind,
    };
    let approvals = ApprovalsFile::default();
    s.scripts.libraries = vec![LoadedLibrary {
        lib,
        scripts: vec![sc],
        trust,
        approvals,
        approvals_src: None,
        approvals_error: None,
    }];
    let _ = s.open_tab(
        id.clone(),
        SQL.into(),
        TabOrigin::Script {
            id: id.clone(),
            path,
            approved_fps: vec![],
        },
    );
    let d = SqlDialect::postgres();
    let fingerprint = prepare(load_script(SQL, &d).expect("l"), &d)
        .expect("p")
        .fingerprint()
        .clone();
    let ap = ApproveState {
        script_id: id,
        lib_dir: dir.into(),
        sql: SQL.into(),
        statements: vec![Classified {
            index: 0,
            kind: DataWrite,
            sql: SQL.into(),
        }],
        vars: std::collections::BTreeMap::new(),
        fingerprint,
        modes: vec![View],
        connections: vec!["prod".into()],
        environments: vec![],
        approved_by: "A".into(),
        note: String::new(),
        focus,
        confirm: false,
    };
    (s, ap)
}
fn recheck(fx: &[Effect]) -> bool {
    fx.contains(&Effect::LoadLibraries)
        && fx.iter().any(|e| matches!(e, Effect::CheckScript { .. }))
}

#[test]
fn dirty_tab_refused() {
    let (mut s, _) = setup(false, "/p", ApproveField::Modes);
    let t0 = Instant::now();
    let _ = update(&mut s, Message::Editor(EditorMsg::Insert(" ".into())), t0);
    assert!(update(&mut s, Message::ApproveScript, t0).is_empty());
    assert_eq!(msg(&s), Some((Level::Error, "save the script first")));
}

#[test]
fn nothing_written_without_confirm() {
    let (mut s, ap) = setup(true, "/t", ApproveField::Confirm);
    let _ = send(&mut s, Message::ApprovalPrepared(ap));
    assert!(k(&mut s, KeyCode::Enter).is_empty() && s.overlay_kind() == OverlayKind::Approve);
    assert!(k(&mut s, KeyCode::Esc).is_empty() && s.overlay_kind() == OverlayKind::None);
}

#[test]
fn confirm_writes_approval() {
    let (mut s, ap) = setup(true, "/t", ApproveField::Modes);
    let want_fp = ap.fingerprint.clone();
    let _ = send(&mut s, Message::ApprovalPrepared(ap));
    (0..5).for_each(|_| assert!(k(&mut s, KeyCode::Tab).is_empty()));
    let _ = k(&mut s, KeyCode::Char('y'));
    let fx = k(&mut s, KeyCode::Enter);
    let [Effect::WriteApproval { lib_dir, approval }] = fx.as_slice() else {
        panic!("{fx:?}")
    };
    assert!(lib_dir == std::path::Path::new("/t") && approval.fingerprint == want_fp);
    assert!(approval.modes == [View] && approval.connections == ["prod"]);
    let fx = send(
        &mut s,
        Message::ApprovalWritten {
            lib_dir: "/t".into(),
            shared: true,
        },
    );
    let w = "approval written — run :trust-library team to activate it";
    assert!(msg(&s) == Some((Level::Info, w)) && recheck(&fx));
}

#[test]
fn empty_grant_refused() {
    let e = "an approval needs at least one mode and one connection or environment";
    let (mut s, base) = setup(false, "/p", ApproveField::Confirm);
    for no_m in [true, false] {
        let mut a = base.clone();
        if no_m {
            a.modes.clear();
        } else {
            a.connections.clear();
            a.environments.clear();
        }
        let _ = send(&mut s, Message::ApprovalPrepared(a));
        let _ = k(&mut s, KeyCode::Char('y'));
        assert!(k(&mut s, KeyCode::Enter).is_empty() && msg(&s) == Some((Level::Error, e)));
    }
}

#[tokio::test]
async fn revoke_reports_count() {
    use datapack::session::SessionContext;
    let tmp = tempfile::tempdir().expect("tmp");
    let dir = tmp.path().join("team");
    std::fs::create_dir(&dir).expect("mkdir");
    let (mut s, ap) = setup(true, &dir.to_string_lossy(), ApproveField::Confirm);
    let toml = format!(
        "[[approval]]\nscript=\"c.sql\"\nfingerprint=\"{}\"\nmodes=[\"view\"]\nconnections=[\"prod\"]\napproved_by=\"A\"\napproved_at=2026-12-10T00:00:00Z\n",
        ap.fingerprint
    );
    std::fs::write(dir.join("approvals.toml"), toml).expect("w");
    let rfx = send(&mut s, Message::RevokeApproval);
    let want = Effect::RevokeApproval {
        lib_dir: dir,
        fingerprint: ap.fingerprint,
    };
    assert!(rfx == [want]);
    let registry = GearRegistry::new();
    let secrets = Arc::new(MemoryStore::new());
    let (vault, idle_revert, runtime_dir) = (None, Duration::from_mins(1), tmp.path().join("rt"));
    let ctx = SessionContext {
        registry,
        secrets,
        vault,
        idle_revert,
        runtime_dir,
    };
    let rt = Runtime::new(tokio::runtime::Handle::current(), ctx, App::Studio)
        .with_settings_path(None)
        .with_trust_path(None);
    let (tx, mut r) = tokio::sync::mpsc::unbounded_channel();
    rt.spawn(rfx[0].clone(), tx);
    let rev = tokio::time::timeout(Duration::from_secs(2), r.recv())
        .await
        .expect("t")
        .expect("r");
    assert!(matches!(rev, Message::ApprovalRevoked { removed: 1 }));
    let pfx = send(&mut s, rev);
    assert!(msg(&s) == Some((Level::Info, "revoked 1 approval")) && recheck(&pfx));
}

#[test]
fn approve_and_revoke_not_in_scout() {
    use CommandId::{ApproveScript, RevokeApproval};
    assert!(
        !lookup("approve-script").expect("a").scout && !lookup("revoke-approval").expect("r").scout
    );
    assert!(for_app(App::Scout).all(|c| !matches!(c.id, ApproveScript | RevokeApproval)));
    let d = Args::default();
    assert!(matches!(
        to_message(ApproveScript, &d),
        Ok(Message::ApproveScript)
    ));
    assert!(matches!(
        to_message(RevokeApproval, &d),
        Ok(Message::RevokeApproval)
    ));
}
