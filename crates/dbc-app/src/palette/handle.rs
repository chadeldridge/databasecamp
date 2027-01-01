//! Key and completion handlers for the command palette overlay.

use std::time::Instant;

use crate::command;
use crate::effect::Effect;
use crate::input::{Key, KeyCode};
use crate::keymap::{Args, CommandId};
use crate::message::Message;
use crate::palette::complete::{self, Completion};
use crate::palette::ex::{self, ExCommand, ExCtx};
use crate::palette::{PaletteForm, cmdline, rank_commands};
use crate::state::{Overlay, State};
use crate::update::update;

fn set_palette_error(state: &mut State, msg: String) {
    if let Overlay::Palette(ref mut p) = state.overlay {
        p.error = Some(msg);
    }
}

pub(crate) fn handle_palette_key(state: &mut State, key: Key, now: Instant) -> Vec<Effect> {
    let is_up = key.code == KeyCode::Up || key == Key::ctrl('p');
    let is_down = key.code == KeyCode::Down || key == Key::ctrl('n');
    let is_printable = !key.mods.ctrl && !key.mods.alt && !key.mods.super_;
    if key.code == KeyCode::Esc {
        state.overlay = Overlay::None;
        return Vec::new();
    }
    if is_up || is_down {
        if let Overlay::Palette(ref mut p) = state.overlay {
            if is_up {
                p.selected = p.selected.saturating_sub(1);
            } else if !p.items.is_empty() {
                p.selected = (p.selected + 1).min(p.items.len() - 1);
            }
        }
        return Vec::new();
    }
    match key.code {
        KeyCode::Left => {
            if let Overlay::Palette(ref mut p) = state.overlay {
                p.cursor = p.cursor.saturating_sub(1);
            }
        }
        KeyCode::Right => {
            if let Overlay::Palette(ref mut p) = state.overlay {
                p.cursor = (p.cursor + 1).min(p.input.chars().count());
            }
        }
        KeyCode::Home => {
            if let Overlay::Palette(ref mut p) = state.overlay {
                p.cursor = 0;
            }
        }
        KeyCode::End => {
            if let Overlay::Palette(ref mut p) = state.overlay {
                p.cursor = p.input.chars().count();
            }
        }
        KeyCode::Backspace => return handle_palette_backspace(state),
        KeyCode::Tab => return handle_palette_tab(state),
        KeyCode::Enter => return handle_palette_enter(state, now),
        KeyCode::Char(ch) if is_printable && !ch.is_control() => {
            let rerank = if let Overlay::Palette(ref mut p) = state.overlay {
                if p.form == PaletteForm::Fuzzy && p.input.is_empty() && ch == ':' {
                    p.switch_to_command_line(":".to_owned());
                    None
                } else {
                    p.insert_char(ch);
                    (p.form == PaletteForm::Fuzzy).then(|| (p.input.clone(), p.origin))
                }
            } else {
                None
            };
            if let Some((query, origin)) = rerank {
                let items = rank_commands(&query, &origin, state);
                if let Overlay::Palette(ref mut p) = state.overlay {
                    p.items = items;
                    p.selected = 0;
                }
            }
        }
        _ => {}
    }
    Vec::new()
}

fn handle_palette_backspace(state: &mut State) -> Vec<Effect> {
    let (close, rerank) = if let Overlay::Palette(ref mut p) = state.overlay {
        if p.input.is_empty() {
            (true, None)
        } else {
            let changed = p.backspace();
            let q = (changed && p.form == PaletteForm::Fuzzy).then(|| (p.input.clone(), p.origin));
            (false, q)
        }
    } else {
        (false, None)
    };
    if close {
        state.overlay = Overlay::None;
    } else if let Some((query, origin)) = rerank {
        let items = rank_commands(&query, &origin, state);
        if let Overlay::Palette(ref mut p) = state.overlay {
            p.items = items;
            p.selected = 0;
        }
    }
    Vec::new()
}

fn handle_palette_tab(state: &mut State) -> Vec<Effect> {
    let query = match &state.overlay {
        Overlay::Palette(p) if p.form == PaletteForm::CommandLine => {
            if p.completions.is_empty() {
                Some(p.input.strip_prefix(':').unwrap_or(&p.input).to_owned())
            } else {
                None
            }
        }
        _ => return Vec::new(),
    };
    let Some(line) = query else {
        if let Overlay::Palette(ref mut p) = state.overlay {
            p.cycle_completion();
        }
        return Vec::new();
    };
    match complete::complete(&line, state) {
        Completion::NeedsPath { prefix } => vec![Effect::CompletePath { prefix }],
        Completion::Candidates(entries) => {
            if !entries.is_empty()
                && let Overlay::Palette(ref mut p) = state.overlay
            {
                p.start_completions(entries);
            }
            Vec::new()
        }
    }
}

pub(crate) fn handle_path_completions(state: &mut State, prefix: &str, entries: Vec<String>) {
    if entries.is_empty() {
        return;
    }
    if let Overlay::Palette(ref mut p) = state.overlay
        && p.form == PaletteForm::CommandLine
        && complete::current_token(&p.input) == prefix
    {
        p.start_completions(entries);
    }
}

fn handle_palette_enter(state: &mut State, now: Instant) -> Vec<Effect> {
    enum Action {
        Fuzzy {
            id: CommandId,
            name: &'static str,
            available: bool,
        },
        CommandLine(String),
        None,
    }
    let action = match &state.overlay {
        Overlay::Palette(p) if p.form == PaletteForm::Fuzzy => {
            p.items
                .get(p.selected)
                .map_or(Action::None, |item| Action::Fuzzy {
                    id: item.id,
                    name: item.name,
                    available: item.available,
                })
        }
        Overlay::Palette(p) => Action::CommandLine(p.input.clone()),
        _ => Action::None,
    };
    match action {
        Action::None => Vec::new(),
        Action::CommandLine(input) => handle_palette_cmdline_enter(state, &input, now),
        Action::Fuzzy {
            id,
            name,
            available,
        } => {
            if !available {
                set_palette_error(state, format!("`{name}` is not available in this context"));
                return Vec::new();
            }
            let spec = command::spec(id);
            if spec.args.iter().any(|a| !a.optional) {
                if let Overlay::Palette(ref mut p) = state.overlay {
                    p.switch_to_command_line(format!(":{name} "));
                }
                return Vec::new();
            }
            match command::to_message(id, &Args::default()) {
                Ok(msg) => {
                    state.overlay = Overlay::None;
                    update(state, msg, now)
                }
                Err(err) => {
                    set_palette_error(state, err.to_string());
                    Vec::new()
                }
            }
        }
    }
}

fn handle_palette_cmdline_enter(state: &mut State, input: &str, now: Instant) -> Vec<Effect> {
    let raw = input.strip_prefix(':').unwrap_or(input);
    if raw.trim().is_empty() {
        state.overlay = Overlay::None;
        return Vec::new();
    }
    let parsed = match cmdline::parse_line(raw) {
        Ok(parsed) => parsed,
        Err(err) => {
            set_palette_error(state, err.to_string());
            return Vec::new();
        }
    };
    let ctx = {
        let buf = &state.editor.current().buffer;
        ExCtx {
            cursor_line: buf.char_to_line(buf.cursor()),
            len_lines: buf.line_count(),
            visual: state.vim.last_visual_lines(),
        }
    };
    let smartcase = state.vim_options.smartcase_search;
    let last_search = state.vim.last_search().map(|s| s.pattern.as_str());
    match cmdline::dispatch_with_opts(&parsed, &ctx, smartcase, last_search) {
        Ok((cmdline::Dispatch::App(msg), _)) => {
            state.overlay = Overlay::None;
            update(state, msg, now)
        }
        Ok((cmdline::Dispatch::Ex(cmd), swapped)) => {
            if !state.vim_mode() && matches!(cmd, ExCommand::Normal { .. }) {
                set_palette_error(state, ex::ExError::NeedsVim("normal").to_string());
                return Vec::new();
            }
            state.overlay = Overlay::None;
            let fx = update(state, Message::Ex(cmd), now);
            if swapped {
                let text = match state.status.message.take() {
                    Some(prev) => format!("backwards range swapped; {}", prev.text),
                    None => "backwards range swapped".to_owned(),
                };
                state.status.set_info(text);
            }
            fx
        }
        Err(err) => {
            set_palette_error(state, err.to_string());
            Vec::new()
        }
    }
}
