use std::path::PathBuf;
use std::time::Instant;

use datapack::guard::App;
use dbc_app::editor::{EditorMsg, EditorTabsMsg, TabOrigin};
use dbc_app::{Message, State, update};

fn send(state: &mut State, msg: Message) {
    let effects = update(state, msg, Instant::now());
    assert!(effects.is_empty());
}

#[test]
fn open_tab_focuses_new_tab_and_routes_editor_messages_to_it() {
    let mut state = State::new(Vec::new(), App::Studio);
    let id = state.open_tab(
        "q.sql".into(),
        "SELECT 1".into(),
        TabOrigin::File(PathBuf::from("q.sql")),
    );
    assert_eq!(
        (
            state.editor.tabs.len(),
            state.editor.active,
            state.editor.tabs[1].id
        ),
        (2, 1, id)
    );
    assert_eq!(state.editor.current_title(), "q.sql");

    send(&mut state, Message::Editor(EditorMsg::Insert("-- ".into())));
    assert_eq!(state.editor.current().buffer.text(), "-- SELECT 1");
    assert_eq!(state.editor.tabs[0].editor.buffer.text(), "");
}

#[test]
fn ctrl_t_opens_scratch_tab() {
    let mut state = State::new(Vec::new(), App::Studio);
    send(&mut state, Message::Tabs(EditorTabsMsg::New));
    assert_eq!((state.editor.tabs.len(), state.editor.active), (2, 1));
    assert_eq!(state.editor.tabs[1].origin, TabOrigin::Scratch);
}

#[test]
fn close_and_reopen_restores_tab_and_text() {
    let mut state = State::new(Vec::new(), App::Studio);
    state.open_tab(
        "report.sql".into(),
        "SELECT 42".into(),
        TabOrigin::File(PathBuf::from("report.sql")),
    );
    send(&mut state, Message::Tabs(EditorTabsMsg::Close));
    assert_eq!((state.editor.tabs.len(), state.editor.closed.len()), (1, 1));

    send(&mut state, Message::Tabs(EditorTabsMsg::ReopenClosed));
    assert_eq!((state.editor.tabs.len(), state.editor.active), (2, 1));
    assert_eq!(state.editor.current_title(), "report.sql");
    assert_eq!(state.editor.current().buffer.text(), "SELECT 42");
}

#[test]
fn closing_last_tab_leaves_one_empty_scratch_tab() {
    let mut state = State::new(Vec::new(), App::Studio);
    send(&mut state, Message::Tabs(EditorTabsMsg::Close));
    assert_eq!((state.editor.tabs.len(), state.editor.closed.len()), (1, 0));

    send(
        &mut state,
        Message::Editor(EditorMsg::Insert("SELECT 1".into())),
    );
    send(&mut state, Message::Tabs(EditorTabsMsg::Close));
    assert_eq!(state.editor.tabs.len(), 1);
    assert_eq!(state.editor.current().buffer.text(), "");
    assert_eq!(state.editor.closed.len(), 1);
    assert_eq!(state.editor.closed[0].editor.buffer.text(), "SELECT 1");
}

#[test]
fn select_tab_and_select_last_clamp_and_cycle() {
    let mut state = State::new(Vec::new(), App::Studio);
    send(&mut state, Message::Tabs(EditorTabsMsg::New));
    send(&mut state, Message::Tabs(EditorTabsMsg::New));

    send(&mut state, Message::Tabs(EditorTabsMsg::Select(0)));
    assert_eq!(state.editor.active, 0);
    send(&mut state, Message::Tabs(EditorTabsMsg::Prev));
    assert_eq!(state.editor.active, 2);
    send(&mut state, Message::Tabs(EditorTabsMsg::Next));
    assert_eq!(state.editor.active, 0);

    send(&mut state, Message::Tabs(EditorTabsMsg::Select(99)));
    assert_eq!(state.editor.active, 2);
    send(&mut state, Message::Tabs(EditorTabsMsg::Select(1)));
    assert_eq!(state.editor.active, 1);
    send(&mut state, Message::Tabs(EditorTabsMsg::SelectLast));
    assert_eq!(state.editor.active, 2);
}

#[test]
fn closed_stack_capped_at_20() {
    let mut state = State::new(Vec::new(), App::Studio);
    for i in 0..25 {
        state.open_tab(
            format!("t{i}.sql"),
            format!("SELECT {i}"),
            TabOrigin::Scratch,
        );
        send(&mut state, Message::Tabs(EditorTabsMsg::Close));
    }
    assert_eq!(state.editor.closed.len(), 20);
    assert_eq!(state.editor.closed[0].title, "t5.sql");
    assert_eq!(
        state.editor.closed.last().expect("non-empty").title,
        "t24.sql"
    );
}
