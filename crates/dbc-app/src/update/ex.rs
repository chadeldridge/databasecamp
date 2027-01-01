//! Ex command, substitute confirmation, normal, and global handlers.

use std::time::Instant;

use crate::effect::Effect;
use crate::input::{Key, KeyCode};
use crate::palette::ex::{self, ExCommand, SubstituteConfirmState, substitute};
use crate::state::{Overlay, State};

use super::replay_keys;

pub(super) fn handle_ex(state: &mut State, cmd: &ExCommand, now: Instant) -> Vec<Effect> {
    match cmd {
        ExCommand::Substitute(sub) if sub.confirm => {
            return start_substitute_confirm(state, sub.clone());
        }
        ExCommand::Normal { range, keys } => return handle_normal_ex(state, *range, keys, now),
        ExCommand::Global(g) => return handle_global_ex(state, g, now),
        _ => {}
    }
    let vim_on = state.vim_mode();
    let editor = state.editor.current_mut();
    let clip = (!vim_on)
        .then(|| match cmd {
            ExCommand::Delete {
                range,
                register: None,
            }
            | ExCommand::Yank {
                range,
                register: None,
            } if range.start <= range.end && range.end < editor.buffer.line_count() => {
                Some(ex::lines::linewise_text(&editor.buffer, *range))
            }
            _ => None,
        })
        .flatten();
    editor.buffer.begin_undo_group();
    let vim = vim_on.then_some(&mut state.vim);
    let result = ex::apply(cmd, &mut editor.buffer, vim);
    editor.buffer.end_undo_group();
    match result {
        Ok(outcome) => {
            if let Some(text) = clip {
                editor.clipboard = text;
            }
            if let Some(msg) = outcome.message {
                state.status.set_info(msg);
            }
        }
        Err(err) => {
            state.status.set_error(err.to_string());
        }
    }
    Vec::new()
}

fn start_substitute_confirm(state: &mut State, cmd: ex::SubstituteCmd) -> Vec<Effect> {
    let buf = &mut state.editor.current_mut().buffer;
    if let Some((line, m)) = substitute::find_next_match(buf, &cmd, cmd.range.start, 0) {
        buf.begin_undo_group();
        let col = buf.line_text(line)[..m.start].chars().count();
        buf.set_cursor(buf.line_to_char(line) + col, None);
        state.overlay = Overlay::SubstituteConfirm(SubstituteConfirmState {
            cmd,
            line,
            byte: m.start,
            done: 0,
        });
    } else {
        state
            .status
            .set_info(substitute::format_outcome(&cmd, 0, 0));
    }
    Vec::new()
}

pub(super) fn handle_substitute_confirm_key(state: &mut State, key: Key) {
    let Overlay::SubstituteConfirm(mut sub) = std::mem::take(&mut state.overlay) else {
        return;
    };
    let buf = &mut state.editor.current_mut().buffer;
    let cur_match = substitute::find_next_match(buf, &sub.cmd, sub.line, sub.byte);
    let action = match key.code {
        KeyCode::Char('y') => 'y',
        KeyCode::Char('n') => 'n',
        KeyCode::Char('a') => 'a',
        KeyCode::Char('l') => 'l',
        KeyCode::Char('q') | KeyCode::Esc => 'q',
        _ => {
            state.overlay = Overlay::SubstituteConfirm(sub);
            return;
        }
    };
    let mut next_pos = None;
    if let Some((line, m)) = cur_match {
        match action {
            'y' | 'l' => {
                let repl_len =
                    substitute::replace_single_match(buf, line, &m, &sub.cmd.replacement);
                sub.done += 1;
                if action == 'y' {
                    next_pos = Some(advance_after(
                        &buf.line_text(line),
                        line,
                        m.start + repl_len,
                        m.is_empty(),
                        sub.cmd.global,
                    ));
                }
            }
            'n' => {
                next_pos = Some(advance_after(
                    &buf.line_text(line),
                    line,
                    m.end,
                    m.is_empty(),
                    sub.cmd.global,
                ));
            }
            'a' => {
                let mut pos = (line, m);
                loop {
                    let repl_len =
                        substitute::replace_single_match(buf, pos.0, &pos.1, &sub.cmd.replacement);
                    sub.done += 1;
                    let (nl, nb) = advance_after(
                        &buf.line_text(pos.0),
                        pos.0,
                        pos.1.start + repl_len,
                        pos.1.is_empty(),
                        sub.cmd.global,
                    );
                    match substitute::find_next_match(buf, &sub.cmd, nl, nb) {
                        Some(n) => pos = n,
                        None => break,
                    }
                }
            }
            _ => {}
        }
    }
    if let Some((nl, nb)) = next_pos
        && let Some((line, m)) = substitute::find_next_match(buf, &sub.cmd, nl, nb)
    {
        let col = buf.line_text(line)[..m.start].chars().count();
        buf.set_cursor(buf.line_to_char(line) + col, None);
        sub.line = line;
        sub.byte = m.start;
        state.overlay = Overlay::SubstituteConfirm(sub);
    } else {
        buf.end_undo_group();
        let msg = if sub.cmd.pattern.has_literal_specials() {
            substitute::LITERAL_PATTERNS_MSG.to_owned()
        } else {
            format!(
                "{} substitution{}",
                sub.done,
                if sub.done == 1 { "" } else { "s" }
            )
        };
        state.status.set_info(msg);
    }
}

fn advance_after(
    line_text: &str,
    line: usize,
    byte: usize,
    was_empty: bool,
    global: bool,
) -> (usize, usize) {
    if !global {
        return (line + 1, 0);
    }
    if was_empty {
        let step = line_text[byte.min(line_text.len())..]
            .chars()
            .next()
            .map_or(1, char::len_utf8);
        let next = byte + step;
        if next > line_text.len() {
            (line + 1, 0)
        } else {
            (line, next)
        }
    } else {
        (line, byte)
    }
}

fn replay_normal_line(state: &mut State, keys: &[Key], line: usize, now: Instant) -> Vec<Effect> {
    let cur = state.editor.current().buffer.line_to_char(line);
    state.editor.current_mut().buffer.set_cursor(cur, None);
    let _ = state.vim.leave_insert();
    replay_keys(state, keys, false, now)
}

fn handle_normal_ex(
    state: &mut State,
    range: ex::LineRange,
    keys: &[Key],
    now: Instant,
) -> Vec<Effect> {
    if !state.vim_mode() {
        state
            .status
            .set_error(ex::ExError::NeedsVim("normal").to_string());
        return Vec::new();
    }
    state.editor.current_mut().buffer.begin_undo_group();
    let mut effects = Vec::new();
    for line in range.start..=range.end {
        if line >= state.editor.current().buffer.line_count() {
            break;
        }
        effects.extend(replay_normal_line(state, keys, line, now));
    }
    state.editor.current_mut().buffer.end_undo_group();
    effects
}

fn handle_global_ex(state: &mut State, cmd: &ex::GlobalCmd, now: Instant) -> Vec<Effect> {
    if matches!(*cmd.command, ExCommand::Normal { .. }) && !state.vim_mode() {
        state
            .status
            .set_error(ex::ExError::NeedsVim("normal").to_string());
        return Vec::new();
    }
    let total = state.editor.current().buffer.line_count();
    let mut marked: Vec<bool> = (0..total)
        .map(|i| {
            i >= cmd.range.start
                && i <= cmd.range.end
                && (cmd
                    .pattern
                    .is_match(&state.editor.current().buffer.line_text(i))
                    != cmd.invert)
        })
        .collect();
    state.editor.current_mut().buffer.begin_undo_group();
    let mut effects = Vec::new();
    while let Some(line) = marked.iter().position(|&m| m) {
        marked[line] = false;
        let prev_len = state.editor.current().buffer.line_count();
        let targeted = ex::global::retarget_to_line(&cmd.command, line);
        effects.extend(handle_ex(state, &targeted, now));
        let new_len = state.editor.current().buffer.line_count();
        if let ExCommand::Move { dest, .. } = targeted
            && dest != line
            && dest != line + 1
            && dest <= marked.len()
        {
            let m = marked.remove(line);
            let at = if dest > line { dest - 1 } else { dest };
            marked.insert(at.min(marked.len()), m);
        } else if new_len < prev_len {
            let end = (line + (prev_len - new_len)).min(marked.len());
            marked.drain(line..end);
        } else if new_len > prev_len {
            let extra = new_len - prev_len;
            marked.splice(line..line, std::iter::repeat_n(false, extra));
        }
    }
    state.editor.current_mut().buffer.end_undo_group();
    if cmd.pattern.has_literal_specials() {
        state.status.set_info(substitute::LITERAL_PATTERNS_MSG);
    }
    effects
}
