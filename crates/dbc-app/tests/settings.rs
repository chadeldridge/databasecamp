use std::time::{Duration, Instant};

use datagear::ExecOpts;
use datapack::guard::App;
use dbc_app::editor::TabOrigin;
use dbc_app::input::Key;
use dbc_app::palette::ex::ExError;
use dbc_app::settings::{Settings, apply_set, parse_settings, render_settings};
use dbc_app::vim::ClipboardPolicy;
use dbc_app::{Effect, Level, Message, Overlay, State, update};

fn t0() -> Instant {
    Instant::now()
}

fn st() -> State {
    State::new(vec![], App::Studio)
}

fn set_ok(s: &Settings, args: &[&str]) -> (Settings, Option<String>) {
    let owned: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    apply_set(s, &owned).unwrap_or_else(|e| panic!("{e}"))
}

fn ex_fx(s: &mut State, cmd: &str) -> Vec<Effect> {
    let prefill = format!(":{cmd}");
    let _ = update(s, Message::OpenPalette { prefill }, t0());
    let enter = Key::parse("enter").unwrap_or_else(|e| panic!("{e}"));
    update(s, Message::Key(enter), t0())
}

#[test]
fn defaults_match_spec() {
    let s = parse_settings("", "settings.toml").unwrap_or_else(|e| panic!("{e}"));
    assert!(s.vim_mode && s.vim.relative_line_numbers && s.vim.smartcase_search);
    assert_eq!(s.vim.use_system_clipboard, ClipboardPolicy::OnYank);
    assert_eq!((s.idle_revert_minutes, s.max_rows), (15, 10_000));
}

#[test]
fn spec_example_parses() {
    let src = "vim_mode = true\n[vim]\nuse_system_clipboard = \"on_yank\"\nrelative_line_numbers = true\nsmartcase_search = true\n";
    let s = parse_settings(src, "settings.toml").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(s, Settings::default());
}

#[test]
fn unknown_key_points_at_line() {
    let err = parse_settings("vim_mode = true\nvim_mod = false\n", "settings.toml").unwrap_err();
    assert_eq!((err.line, err.file.as_str()), (2, "settings.toml"));
    assert!(err.msg.contains("vim_mod"));
    assert!(err.to_string().starts_with("settings.toml:2:"));

    let nested = parse_settings(
        "vim_mode = true\n[vim]\nsmartcase = false\n",
        "settings.toml",
    )
    .unwrap_err();
    assert_eq!(nested.line, 3);
    assert!(nested.msg.contains("smartcase"));
}

#[test]
fn range_checked() {
    let e1 = parse_settings("max_rows = 0\n", "settings.toml").unwrap_err();
    assert_eq!(e1.line, 1);
    assert!(e1.msg.contains("max_rows"));
    assert!(parse_settings("max_rows = 1000001\n", "s").is_err());
    assert!(parse_settings("idle_revert_minutes = 0\n", "s").is_err());
    assert!(parse_settings("idle_revert_minutes = 2000\n", "s").is_err());
    let ok = parse_settings("idle_revert_minutes = 1440\nmax_rows = 1000000\n", "s")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((ok.idle_revert_minutes, ok.max_rows), (1440, 1_000_000));
}

#[test]
fn set_forms() {
    let d = Settings::default();
    assert!(!set_ok(&d, &["novim_mode"]).0.vim_mode);
    assert!(!set_ok(&d, &["vim_mode!"]).0.vim_mode);
    let off = Settings {
        vim_mode: false,
        ..d.clone()
    };
    assert!(set_ok(&off, &["vim_mode"]).0.vim_mode);
    assert_eq!(
        set_ok(&d, &["use_system_clipboard=always"])
            .0
            .vim
            .use_system_clipboard,
        ClipboardPolicy::Always
    );
    assert_eq!(set_ok(&d, &["max_rows=500"]).0.max_rows, 500);
    assert_eq!(
        set_ok(&d, &["max_rows?"]).1.as_deref(),
        Some("max_rows=10000")
    );
    assert_eq!(
        set_ok(&d, &["use_system_clipboard?"]).1.as_deref(),
        Some("use_system_clipboard=on_yank")
    );
    assert!(matches!(
        apply_set(&d, &["max_rows=500".into(), "bogus".into()]),
        Err(ExError::Syntax(_))
    ));
    for bad in [
        "max_rows=0",
        "idle_revert_minutes=1441",
        "max_rows!",
        "nomax_rows",
    ] {
        assert!(apply_set(&d, &[bad.into()]).is_err(), "{bad}");
    }
}

#[test]
fn set_persists_and_syncs_state() {
    let mut s = st();
    let fx = ex_fx(&mut s, "set norelative_line_numbers");
    assert!(!s.settings.vim.relative_line_numbers && !s.vim_options.relative_line_numbers);
    assert!(matches!(s.overlay, Overlay::None));
    assert!(fx.contains(&Effect::SaveSettings(s.settings.clone())));
    let fx2 = ex_fx(&mut s, "set idle_revert_minutes=30");
    assert_eq!(s.idle_revert, Duration::from_mins(30));
    assert!(fx2.contains(&Effect::SetIdleRevert(Duration::from_mins(30))));
    assert!(fx2.contains(&Effect::SaveSettings(s.settings.clone())));
    assert!(ex_fx(&mut s, "set max_rows?").is_empty());
    let text = s.status.message.as_ref().map(|m| m.text.as_str());
    assert_eq!(text, Some("max_rows=10000"));
    assert!(ex_fx(&mut s, "set max_rows=500 bogus").is_empty());
    assert_eq!(s.settings.max_rows, 10_000);
    let level = s.status.message.as_ref().map(|m| m.level);
    assert_eq!(level, Some(Level::Error));
}

#[test]
fn run_and_toggle_vim_use_settings() {
    let mut s = st();
    let _ = update(&mut s, Message::Set(vec!["max_rows=42".into()]), t0());
    let _ = s.open_tab("q.sql".into(), "SELECT 1".into(), TabOrigin::Scratch);
    let opts = ExecOpts { max_rows: 42 };
    let text = "SELECT 1".into();
    assert_eq!(
        update(&mut s, Message::Run, t0()),
        vec![Effect::RunAdhoc { text, opts }]
    );
    let fx = update(&mut s, Message::ToggleVim, t0());
    assert!(!s.settings.vim_mode && !s.vim_mode());
    assert_eq!(fx, vec![Effect::SaveSettings(s.settings.clone())]);
}

#[test]
fn roundtrip() {
    let s = Settings {
        max_rows: 7,
        idle_revert_minutes: 25,
        vim_mode: false,
        ..Settings::default()
    };
    assert_eq!(
        parse_settings(&render_settings(&s), "s").unwrap_or_else(|e| panic!("{e}")),
        s
    );
}
