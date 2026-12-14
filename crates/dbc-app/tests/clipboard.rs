//! Headless tests for Vim clipboard policies, effects, and fallback notices.

use std::sync::Arc;
use std::time::{Duration, Instant};

use datapack::credential::MemoryStore;
use datapack::guard::App;
use datapack::registry::GearRegistry;
use datapack::session::SessionContext;
use dbc_app::editor::Buffer;
use dbc_app::message::PasteSpec;
use dbc_app::runtime::{Clipboard, ClipboardError, MemoryClipboard, Runtime};
use dbc_app::vim::{self, ClipboardPolicy, RegisterKind};
use dbc_app::{Effect, Focus, Message, State, update};
use tokio::sync::mpsc;

fn state_with(text: &str, cursor: usize, policy: ClipboardPolicy) -> State {
    let mut s = State::new(vec![], App::Studio);
    s.focus = Focus::Editor;
    s.vim_options.use_system_clipboard = policy;
    s.editor.current_mut().buffer = Buffer::from_text(text);
    s.editor.current_mut().buffer.set_cursor(cursor, None);
    s
}

fn feed(state: &mut State, seq: &str) -> Vec<Effect> {
    let now = Instant::now();
    let mut effects = Vec::new();
    for k in vim::keys::parse(seq).expect("valid keys") {
        effects.extend(update(state, Message::Key(k), now));
    }
    effects
}

fn drive_with_clipboard(state: &mut State, seq: &str, cb: &mut MemoryClipboard) -> Vec<Effect> {
    let now = Instant::now();
    let mut all = Vec::new();
    for k in vim::keys::parse(seq).expect("valid keys") {
        let effects = update(state, Message::Key(k), now);
        for eff in effects {
            all.push(eff.clone());
            match eff {
                Effect::ClipboardSet(ref text) if cb.set(text).is_err() => {
                    let _ = update(state, Message::ClipboardFailed { paste: None }, now);
                }
                Effect::ClipboardGet { paste } => {
                    let reply = match cb.get() {
                        Ok(text) => Message::ClipboardText { text, paste },
                        Err(_) => Message::ClipboardFailed { paste: Some(paste) },
                    };
                    let _ = update(state, reply, now);
                }
                _ => {}
            }
        }
    }
    all
}

#[test]
fn on_yank_copies_yanks_not_deletes() {
    let mut s = state_with("foo bar baz", 4, ClipboardPolicy::OnYank);
    let yank_eff = feed(&mut s, "yw");
    assert_eq!(yank_eff, vec![Effect::ClipboardSet("bar ".to_owned())]);

    let del_eff = feed(&mut s, "dw");
    assert!(
        !del_eff.iter().any(|e| matches!(e, Effect::ClipboardSet(_))),
        "unexpected ClipboardSet on delete: {del_eff:?}"
    );
}

#[test]
fn always_copies_deletes_and_pastes_from_clipboard() {
    let mut s = state_with("foo bar baz", 4, ClipboardPolicy::Always);
    let mut cb = MemoryClipboard::default();

    let del_eff = drive_with_clipboard(&mut s, "dw", &mut cb);
    assert_eq!(del_eff, vec![Effect::ClipboardSet("bar ".to_owned())]);
    assert_eq!(cb.text.as_deref(), Some("bar "));

    cb.text = Some("Z".to_owned());
    let paste_eff = drive_with_clipboard(&mut s, "p", &mut cb);
    assert!(
        paste_eff
            .iter()
            .any(|e| matches!(e, Effect::ClipboardGet { .. })),
        "expected ClipboardGet on unnamed p under Always"
    );
    assert_eq!(s.editor.current().buffer.text(), "foo bZaz");
}

#[test]
fn never_only_explicit_plus() {
    let mut s = state_with("foo bar baz", 4, ClipboardPolicy::Never);
    assert!(feed(&mut s, "yw").is_empty());

    let plus_eff = feed(&mut s, "\"+yw");
    assert_eq!(plus_eff, vec![Effect::ClipboardSet("bar ".to_owned())]);
}

#[test]
fn clipboard_failure_falls_back_to_unnamed() {
    let mut s = state_with("foo bar baz", 4, ClipboardPolicy::OnYank);
    let mut cb = MemoryClipboard {
        text: None,
        fail: true,
    };

    let _ = drive_with_clipboard(&mut s, "yw", &mut cb);
    let _ = drive_with_clipboard(&mut s, "\"+p", &mut cb);

    assert_eq!(s.editor.current().buffer.text(), "foo bbar ar baz");
    assert_eq!(
        s.status.message.as_ref().map(|m| m.text.as_str()),
        Some("clipboard unavailable; used the unnamed register")
    );
}

#[test]
fn clipboard_error_display_has_no_content() {
    assert_eq!(ClipboardError.to_string(), "clipboard unavailable");
}

#[tokio::test]
async fn runtime_executes_clipboard_effects() {
    let spec = PasteSpec {
        before: false,
        count: 1,
        kind: RegisterKind::Charwise,
    };
    let handle = tokio::runtime::Handle::current();
    let ctx = || SessionContext {
        registry: GearRegistry::new(),
        secrets: Arc::new(MemoryStore::new()),
        vault: None,
        idle_revert: Duration::from_mins(1),
        runtime_dir: std::env::temp_dir().join("dbc-app-clipboard-test"),
    };

    let rt = Runtime::new(handle.clone(), ctx(), App::Studio)
        .with_clipboard(Box::new(MemoryClipboard::default()));
    let (tx, mut rx) = mpsc::unbounded_channel();
    rt.spawn(Effect::ClipboardSet("SELECT 1\n".to_owned()), tx.clone());
    tokio::task::yield_now().await;
    rt.spawn(Effect::ClipboardGet { paste: spec }, tx);
    let msg = rx.recv().await.expect("clipboard reply");
    assert!(matches!(
        msg,
        Message::ClipboardText { text, paste } if text == "SELECT 1\n" && paste == spec
    ));

    let failing =
        Runtime::new(handle, ctx(), App::Studio).with_clipboard(Box::new(MemoryClipboard {
            text: None,
            fail: true,
        }));
    let (tx2, mut rx2) = mpsc::unbounded_channel();
    failing.spawn(Effect::ClipboardSet("x".to_owned()), tx2.clone());
    failing.spawn(Effect::ClipboardGet { paste: spec }, tx2);
    let first = rx2.recv().await.expect("first failure");
    let second = rx2.recv().await.expect("second failure");
    assert!(matches!(
        (&first, &second),
        (
            Message::ClipboardFailed { paste: None },
            Message::ClipboardFailed { paste: Some(_) }
        ) | (
            Message::ClipboardFailed { paste: Some(_) },
            Message::ClipboardFailed { paste: None }
        )
    ));
}
