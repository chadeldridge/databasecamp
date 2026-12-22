use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use datapack::credential::MemoryStore;
use datapack::guard::App;
use datapack::registry::GearRegistry;
use datapack::script::{
    LibraryKind::{Personal, Shared},
    LibraryRef, LoadedLibrary, TrustState, TrustStore, parse_approvals,
};
use datapack::session::SessionContext;
use dbc_app::command::{Args, CommandId, for_app, lookup, to_message};
use dbc_app::input::{Key, KeyCode};
use dbc_app::scripts::diff::{DiffLine, line_diff};
use dbc_app::{Effect, Level, Message, Overlay, OverlayKind, Runtime, State, update};
use tokio::sync::mpsc;

const TIMEOUT: Duration = Duration::from_secs(2);
const FP: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

fn approvals(s: &str) -> String {
    format!(
        "[[approval]]\nscript = \"{s}\"\nfingerprint = \"{FP}\"\nmodes = [\"view\"]\nconnections = [\"prod\"]\napproved_by = \"Alice\"\napproved_at = 2026-12-10T00:00:00Z\n"
    )
}

fn lib(
    label: &str,
    kind: datapack::script::LibraryKind,
    trust: TrustState,
    src: Option<String>,
) -> LoadedLibrary {
    let dir = PathBuf::from(format!("/{label}"));
    let approvals = src
        .as_deref()
        .map_or_else(Default::default, |s| parse_approvals(s).expect("valid"));
    LoadedLibrary {
        lib: LibraryRef {
            label: label.to_owned(),
            dir,
            kind,
        },
        scripts: vec![],
        trust,
        approvals,
        approvals_src: src,
        approvals_error: None,
    }
}

fn send(s: &mut State, msg: Message) -> Vec<Effect> {
    update(s, msg, Instant::now())
}

fn state_with(libs: Vec<LoadedLibrary>) -> State {
    let mut s = State::new(vec![], App::Studio);
    let _ = send(&mut s, Message::LibrariesLoaded(libs));
    s
}

fn rt(trust_path: PathBuf) -> Runtime {
    let ctx = SessionContext {
        registry: GearRegistry::new(),
        secrets: Arc::new(MemoryStore::new()),
        vault: None,
        idle_revert: Duration::from_mins(1),
        runtime_dir: std::env::temp_dir().join("dbc-app-trust-test"),
    };
    Runtime::new(tokio::runtime::Handle::current(), ctx, App::Studio)
        .with_trust_path(Some(trust_path))
        .with_settings_path(None)
}

async fn recv(rx: &mut mpsc::UnboundedReceiver<Message>) -> Message {
    tokio::time::timeout(TIMEOUT, rx.recv())
        .await
        .expect("timeout")
        .expect("closed")
}

fn store(path: &Path) -> TrustStore {
    TrustStore::open(path, None).expect("open trust store")
}

fn setup_lib(approvals_text: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let lib_dir = tmp.path().join("team");
    std::fs::create_dir(&lib_dir).expect("mkdir");
    std::fs::write(lib_dir.join("approvals.toml"), approvals_text).expect("write");
    let trust_path = tmp.path().join("data/trust.toml");
    (tmp, lib_dir, trust_path)
}

#[test]
fn diff_basic() {
    use DiffLine::{Added, Removed, Same};
    assert_eq!(
        line_diff("a\nb\nc", "a\nx\nc"),
        [
            Same("a".into()),
            Removed("b".into()),
            Added("x".into()),
            Same("c".into())
        ]
    );
}

#[test]
fn diff_from_empty() {
    use DiffLine::Added;
    assert_eq!(
        line_diff("", "line1\nline2"),
        [Added("line1".into()), Added("line2".into())]
    );
    assert!(line_diff("", "").is_empty());
}

#[test]
fn confirm_trusts_shown_text() {
    let shown = approvals("a.sql");
    let mut s = state_with(vec![lib(
        "team",
        Shared,
        TrustState::Untrusted,
        Some(shown.clone()),
    )]);
    assert!(send(&mut s, Message::TrustLibrary("team".into())).is_empty());
    assert_eq!(s.overlay_kind(), OverlayKind::Trust);
    let Overlay::Trust(r) = &s.overlay else {
        panic!("expected Overlay::Trust")
    };
    assert_eq!(
        (r.lib_label.as_str(), r.lib_dir.as_path()),
        ("team", Path::new("/team"))
    );
    assert_eq!(r.approvals_src, shown);
    assert!(r.diff.iter().all(|l| matches!(l, DiffLine::Added(_))));
    let fx = send(&mut s, Message::Key(Key::plain(KeyCode::Enter)));
    assert_eq!(s.overlay_kind(), OverlayKind::None);
    assert_eq!(
        fx,
        [Effect::Trust {
            lib_dir: PathBuf::from("/team"),
            approvals_src: shown
        }]
    );
}

#[test]
fn trust_changed_noop_and_scout_commands() {
    let (old, new) = (approvals("old.sql"), approvals("new.sql"));
    let mut s = state_with(vec![
        lib(
            "chg",
            Shared,
            TrustState::Changed {
                previous: old.clone(),
            },
            Some(new.clone()),
        ),
        lib(
            "personal",
            Personal,
            TrustState::Personal,
            Some(new.clone()),
        ),
        lib("trusted", Shared, TrustState::Trusted, Some(new.clone())),
        lib("empty", Shared, TrustState::Untrusted, None),
    ]);
    let _ = send(&mut s, Message::TrustLibrary("chg".into()));
    let Overlay::Trust(r) = &s.overlay else {
        panic!("expected Overlay::Trust")
    };
    assert_eq!(r.diff, line_diff(&old, &new));
    let _ = send(&mut s, Message::Key(Key::plain(KeyCode::Esc)));
    for (label, want) in [
        ("personal", "personal"),
        ("trusted", "already trusted"),
        ("empty", "this library has no approvals.toml"),
    ] {
        assert!(send(&mut s, Message::TrustLibrary(label.into())).is_empty());
        assert_eq!(s.overlay_kind(), OverlayKind::None);
        assert!(
            s.status
                .message
                .as_ref()
                .expect("status")
                .text
                .contains(want)
        );
    }
    assert!(
        lookup("trust-library").expect("cmd").scout
            && lookup("untrust-library").expect("cmd").scout
    );
    assert!(for_app(App::Scout).any(|c| c.id == CommandId::TrustLibrary));
    assert!(for_app(App::Scout).any(|c| c.id == CommandId::UntrustLibrary));
    let args = |v: &str| Args {
        bang: false,
        values: vec![v.into()],
    };
    assert!(
        matches!(to_message(CommandId::TrustLibrary, &args("team")), Ok(Message::TrustLibrary(l)) if l == "team")
    );
    assert!(
        matches!(to_message(CommandId::UntrustLibrary, &args("/gone")), Ok(Message::UntrustLibrary(t)) if t == "/gone")
    );
    assert_eq!(
        send(&mut s, Message::UntrustLibrary("trusted".into())),
        [Effect::Untrust {
            lib_dir: "/trusted".into()
        }]
    );
    assert_eq!(
        send(&mut s, Message::UntrustLibrary("/gone".into())),
        [Effect::Untrust {
            lib_dir: "/gone".into()
        }]
    );
    let _ = send(&mut s, Message::TrustFailed("boom".into()));
    assert_eq!(
        s.status
            .message
            .as_ref()
            .map(|m| (m.level, m.text.as_str())),
        Some((Level::Error, "boom"))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changed_during_review_refused() {
    let (shown, modified) = (approvals("shown.sql"), approvals("modified.sql"));
    let (_tmp, lib_dir, trust_path) = setup_lib(&modified);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let fx = Effect::Trust {
        lib_dir: lib_dir.clone(),
        approvals_src: shown,
    };
    rt(trust_path.clone()).spawn(fx, tx);
    assert!(matches!(
        recv(&mut rx).await,
        Message::TrustFailed(e) if e == "approvals.toml changed while you were reviewing it; review again"
    ));
    let st = store(&trust_path).state(&lib_dir, &modified);
    assert_eq!(st, TrustState::Untrusted);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn runtime_trust_and_untrust_by_missing_path() {
    let src = approvals("ok.sql");
    let (_tmp, lib_dir, trust_path) = setup_lib(&src);
    let canon = std::fs::canonicalize(&lib_dir).expect("canon");
    let runtime = rt(trust_path.clone());
    let (tx, mut rx) = mpsc::unbounded_channel();
    let fx = Effect::Trust {
        lib_dir: lib_dir.clone(),
        approvals_src: src.clone(),
    };
    runtime.spawn(fx, tx.clone());
    assert!(matches!(recv(&mut rx).await, Message::SetStatus(_)));
    assert!(matches!(recv(&mut rx).await, Message::LibrariesLoaded(_)));
    assert_eq!(
        store(&trust_path).state(&lib_dir, &src),
        TrustState::Trusted
    );
    std::fs::remove_dir_all(&lib_dir).expect("rmdir");
    runtime.spawn(
        Effect::Untrust {
            lib_dir: canon.clone(),
        },
        tx,
    );
    assert!(matches!(recv(&mut rx).await, Message::SetStatus(_)));
    assert!(matches!(recv(&mut rx).await, Message::LibrariesLoaded(_)));
    assert!(!store(&trust_path).untrust_path(&canon).expect("untrust"));
}
