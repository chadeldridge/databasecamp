//! Integration tests for CSV export message handling in `dbc-app`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use datagear::{AccessMode, Column, StatementResult, Value};
use datapack::guard::App;
use datapack::session::RunOutcome;
use dbc_app::{Effect, Level, Message, State, update};

fn t0() -> Instant {
    Instant::now()
}

fn state_with_result() -> State {
    let mut state = State::new(Vec::new(), App::Studio);
    state.grid.set_results(RunOutcome {
        results: vec![StatementResult {
            columns: vec![Column {
                name: "id".to_owned(),
                type_name: None,
            }],
            rows: vec![vec![Value::Int(1)], vec![Value::Int(2)]],
            rows_affected: None,
            truncated: false,
            total_rows: None,
        }],
        statements: Vec::new(),
        login_mode: AccessMode::View,
        approval: None,
        elapsed: Duration::from_millis(1),
    });
    state
}

#[test]
fn export_without_result_sets_error() {
    let mut state = State::new(Vec::new(), App::Studio);
    let fx = update(
        &mut state,
        Message::ExportCsv {
            path: PathBuf::from("/tmp/out.csv"),
            overwrite: false,
        },
        t0(),
    );
    assert!(fx.is_empty());
    let msg = state.status.message.as_ref().expect("status message");
    assert_eq!(msg.level, Level::Error);
    assert_eq!(msg.text, "nothing to export");
}

#[test]
fn export_with_result_emits_write_effect() {
    let mut state = state_with_result();
    let path = PathBuf::from("/tmp/out.csv");
    let fx = update(
        &mut state,
        Message::ExportCsv {
            path: path.clone(),
            overwrite: true,
        },
        t0(),
    );
    assert_eq!(
        fx,
        vec![Effect::WriteExport {
            path,
            contents: "id\n1\n2\n".to_owned(),
            overwrite: true,
        }]
    );
}

#[test]
fn export_done_and_failed_update_status() {
    let mut state = State::new(Vec::new(), App::Studio);
    let path = PathBuf::from("/tmp/out.csv");

    let fx = update(
        &mut state,
        Message::ExportDone {
            path: path.clone(),
            rows: 2,
        },
        t0(),
    );
    assert!(fx.is_empty());
    let msg = state.status.message.as_ref().expect("done status");
    assert_eq!(msg.level, Level::Info);
    assert!(msg.text.contains("2 rows"));
    assert!(msg.text.contains("/tmp/out.csv"));

    let fx = update(
        &mut state,
        Message::ExportFailed {
            path,
            error: "file exists; use :export! to overwrite".to_owned(),
        },
        t0(),
    );
    assert!(fx.is_empty());
    let msg = state.status.message.as_ref().expect("failed status");
    assert_eq!(msg.level, Level::Error);
    assert_eq!(msg.text, "file exists; use :export! to overwrite");
}
