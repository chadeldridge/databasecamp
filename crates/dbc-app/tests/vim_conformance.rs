//! Data-driven Vim conformance harness.
//!
//! Each TOML table under `tests/vim/` defines `[[case]]` entries specifying `before`,
//! `keys`, and `after`. The cursor marker `‸` (`U+2038`) appears exactly once in
//! `before` and `after` and always precedes the character the cursor rests on; on an
//! empty line or empty buffer it stands alone.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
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

struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(path: PathBuf) -> Self {
        fs::create_dir_all(&path).expect("create temp xdg dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn nvim_available() -> bool {
    match Command::new("nvim").arg("--version").output() {
        Ok(out) => out.status.success(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => panic!("failed to invoke nvim --version: {err}"),
    }
}

fn char_pos_to_nvim_line_col(text: &str, cursor: usize) -> (usize, usize) {
    let byte_off = text
        .char_indices()
        .nth(cursor)
        .map_or(text.len(), |(i, _)| i);
    let prefix = &text[..byte_off];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let line_start = prefix.rfind('\n').map_or(0, |i| i + 1);
    let col = (byte_off - line_start) + 1;
    (line, col)
}

fn nvim_line_col_to_char_pos(text: &str, line: usize, col: usize) -> usize {
    let target_line = line.saturating_sub(1);
    let mut byte_off = 0usize;
    for (idx, segment) in text.split('\n').enumerate() {
        if idx == target_line {
            let col_byte = col.saturating_sub(1).min(segment.len());
            let mut pos = byte_off + col_byte;
            while pos > byte_off && !text.is_char_boundary(pos) {
                pos -= 1;
            }
            return text[..pos].chars().count();
        }
        byte_off += segment.len() + 1;
    }
    text.chars().count()
}

fn run_case_neovim(file: &Path, case: &Case, idx: usize) {
    let (text, cursor) = split_marker(&case.before, &case.name);
    let (line, col) = char_pos_to_nvim_line_col(&text, cursor);

    let pid = std::process::id();
    let dir = std::env::temp_dir();
    let in_file = TempFile(dir.join(format!("dbc-nvim-{pid}-{idx}.in")));
    let out_file = TempFile(dir.join(format!("dbc-nvim-{pid}-{idx}.out")));
    let pos_file = TempFile(dir.join(format!("dbc-nvim-{pid}-{idx}.pos")));

    fs::write(&in_file.0, &text).expect("write nvim input");

    let xdg_dir = TempDir::new(dir.join(format!("dbc-nvim-xdg-{pid}-{idx}")));
    let state_dir = xdg_dir.0.join("state");
    let data_dir = xdg_dir.0.join("data");
    let config_dir = xdg_dir.0.join("config");
    let cache_dir = xdg_dir.0.join("cache");

    let opts = if case.smartcase == Some(false) {
        "set noswapfile sw=4 ts=4 et noai sol nofixeol"
    } else {
        "set noswapfile sw=4 ts=4 et noai sol nofixeol ic scs"
    };
    let escaped_keys = case.keys.replace('\'', "''");
    let feed = format!(
        "call feedkeys(nvim_replace_termcodes('{escaped_keys}', v:true, v:true, v:true), 'xt')"
    );
    let pos_escaped = pos_file.0.to_string_lossy().replace('\'', "''");
    let write_pos = format!("call writefile([line('.'), col('.')], '{pos_escaped}')");
    let write_out = format!("wq! {}", out_file.0.display());

    let output = Command::new("nvim")
        .env("XDG_STATE_HOME", &state_dir)
        .env("XDG_DATA_HOME", &data_dir)
        .env("XDG_CONFIG_HOME", &config_dir)
        .env("XDG_CACHE_HOME", &cache_dir)
        .args([
            "--clean",
            "--headless",
            "-n",
            "--cmd",
            opts,
            "-c",
            &format!("call cursor({line}, {col})"),
            "-c",
            &feed,
            "-c",
            &write_pos,
            "-c",
            &write_out,
        ])
        .arg(&in_file.0)
        .output()
        .expect("run nvim");

    assert!(
        output.status.success(),
        "{} :: {:?}: nvim failed ({:?}): {}",
        file.display(),
        case.name,
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );

    let out_text = fs::read_to_string(&out_file.0).expect("read nvim output");
    let raw_pos = fs::read_to_string(&pos_file.0).expect("read nvim pos");
    let mut lines = raw_pos.lines();
    let out_line: usize = lines
        .next()
        .expect("nvim line")
        .trim()
        .parse()
        .expect("parse nvim line");
    let out_col: usize = lines
        .next()
        .expect("nvim col")
        .trim()
        .parse()
        .expect("parse nvim col");

    let out_cursor = nvim_line_col_to_char_pos(&out_text, out_line, out_col);
    let mut buf = Buffer::from_text(&out_text);
    buf.set_cursor(out_cursor, None);
    let actual = render_cursor(&buf);

    assert_eq!(
        actual,
        case.after,
        "{} :: {:?} (nvim verification, before={:?}, keys={:?})\n  expect: {:?}\n  actual: {:?}",
        file.display(),
        case.name,
        case.before,
        case.keys,
        case.after,
        actual
    );
}

#[test]
#[ignore = "requires local nvim binary on PATH"]
fn tables_match_neovim() {
    if !nvim_available() {
        eprintln!("skipping tables_match_neovim: nvim not found on PATH");
        return;
    }

    let mut idx = 0usize;
    for file in table_files() {
        let raw = fs::read_to_string(&file).expect("read table");
        let table: TableFile = toml::from_str(&raw).expect("parse table");
        for case in &table.cases {
            if case.clipboard.is_some() {
                continue;
            }
            run_case_neovim(&file, case, idx);
            idx += 1;
        }
    }
    assert!(idx > 0, "expected at least one conformance case");
}
