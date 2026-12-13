//! Data-driven Vim conformance harness.
//!
//! Each TOML table under `tests/vim/` defines `[[case]]` entries specifying `before`,
//! `keys`, and `after`. The cursor marker `‸` (`U+2038`) appears exactly once in
//! `before` and `after` and always precedes the character the cursor rests on; on an
//! empty line or empty buffer it stands alone.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use datapack::guard::App;
use dbc_app::editor::Buffer;
use dbc_app::vim::{self, ClipboardPolicy, RegisterKind};
use dbc_app::{Focus, Message, State, update};
use serde::Deserialize;

const CURSOR_MARKER: char = '‸';

#[derive(Debug, Deserialize)]
struct TableFile {
    #[serde(rename = "case")]
    cases: Vec<Case>,
}

#[derive(Debug, Deserialize)]
struct Case {
    name: String,
    before: String,
    keys: String,
    after: String,
    mode: Option<String>,
    register: Option<toml::Table>,
    clipboard: Option<String>,
    smartcase: Option<bool>,
    nvim: String,
}

fn split_marker(spec: &str, label: &str) -> (String, usize) {
    assert_eq!(
        spec.matches(CURSOR_MARKER).count(),
        1,
        "{label}: bad marker in {spec:?}"
    );
    let (pre, suf) = spec.split_once(CURSOR_MARKER).expect("marker present");
    (format!("{pre}{suf}"), pre.chars().count())
}

fn render_cursor(buf: &Buffer) -> String {
    let text = buf.text();
    let byte = text
        .char_indices()
        .nth(buf.cursor())
        .map_or(text.len(), |(i, _)| i);
    format!("{}{CURSOR_MARKER}{}", &text[..byte], &text[byte..])
}

fn table_files() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vim");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("read tests/vim")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("toml"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no tables under {}", dir.display());
    files
}

fn run_case(file: &Path, case: &Case) {
    assert!(!case.nvim.trim().is_empty(), "{}: missing nvim", case.name);
    let (text, cursor) = split_marker(&case.before, &case.name);
    let _ = split_marker(&case.after, &case.name);

    let mut state = State::new(vec![], App::Studio);
    state.focus = Focus::Editor;
    state.editor.current_mut().buffer = Buffer::from_text(&text);
    state.editor.current_mut().buffer.set_cursor(cursor, None);
    if let Some(policy) = case.clipboard.as_deref() {
        state.vim_options.use_system_clipboard = match policy {
            "always" => ClipboardPolicy::Always,
            "never" => ClipboardPolicy::Never,
            "on_yank" => ClipboardPolicy::OnYank,
            other => panic!("{}: unknown clipboard {other:?}", case.name),
        };
    }
    if let Some(smartcase) = case.smartcase {
        state.vim_options.smartcase_search = smartcase;
    }

    let now = Instant::now();
    for key in vim::keys::parse(&case.keys).expect("valid keys") {
        let _ = update(&mut state, Message::Key(key), now);
    }

    let actual = render_cursor(&state.editor.current().buffer);
    assert_eq!(
        actual,
        case.after,
        "{} :: {:?} (before={:?}, keys={:?})\n  expect: {:?}\n  actual: {:?}",
        file.display(),
        case.name,
        case.before,
        case.keys,
        case.after,
        actual
    );
    if let Some(mode) = case.mode.as_deref() {
        assert!(
            state.vim.mode_label().eq_ignore_ascii_case(mode),
            "{}: mode {mode}",
            case.name
        );
    }
    if let Some(ref exp) = case.register {
        let ch = exp["name"]
            .as_str()
            .expect("name")
            .chars()
            .next()
            .expect("char");
        let reg = state.vim.registers().get(ch).expect("register set");
        assert_eq!(
            reg.text,
            exp["text"].as_str().expect("text"),
            "{}: reg text",
            case.name
        );
        let kind = match exp["kind"].as_str().expect("kind") {
            "charwise" => RegisterKind::Charwise,
            "linewise" => RegisterKind::Linewise,
            "blockwise" => RegisterKind::Blockwise,
            other => panic!("{}: unknown register kind {other:?}", case.name),
        };
        assert_eq!(reg.kind, kind, "{}: reg kind", case.name);
    }
}

#[test]
fn vim_conformance_tables_pass() {
    let mut total = 0usize;
    for file in table_files() {
        let raw = fs::read_to_string(&file).expect("read table");
        let table: TableFile = toml::from_str(&raw).expect("parse table");
        for case in &table.cases {
            run_case(&file, case);
            total += 1;
        }
    }
    assert!(total > 0, "expected at least one conformance case");
}
