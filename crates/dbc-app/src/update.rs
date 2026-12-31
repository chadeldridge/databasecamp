//! Pure TEA state transition function.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use datagear::sql::{StatementSpan, split_spans};
use datagear::{AccessMode, ExecOpts};
use datapack::guard::App;
use datapack::script::all_effective_approvals;

use crate::command;
use crate::editor::{EditorMsg, TabOrigin};
use crate::effect::Effect;
use crate::history::HistoryOverlayState;
use crate::input::{Key, KeyCode};
use crate::keymap::{self, Args, CommandId, Context, KEY_SEQUENCE_TIMEOUT, Resolution};
use crate::message::{GridMsg, Message, ModeChangeReason, PasteSpec};
use crate::mode::format_idle_duration;
use crate::palette::complete::{self, Completion};
use crate::palette::ex::{self, ExCommand, ExCtx, SubstituteConfirmState, substitute};
use crate::palette::{PaletteForm, PaletteState, cmdline, rank_commands};
use crate::scripts::browser::{self, ScriptBrowserState};
use crate::state::{
    ApprovalBadge, ConfirmState, Conn, Focus, Overlay, OverlayKind, PaneSearch, RunChoice,
    RunChoiceState, RunState, State,
};
use crate::vim::registers::{Register, RegisterKind};
use crate::vim::{self, ClipboardPolicy, VimMode, VimOutcome};

const ALREADY_RUNNING_MSG: &str = "a query is already running — F8 cancels";
const SCOUT_LOCKED_MSG: &str = "DataScout is locked to VIEW";
const CLIPBOARD_UNAVAILABLE_MSG: &str = "clipboard unavailable; used the unnamed register";
const SCRIPT_CHECK_DEBOUNCE: Duration = Duration::from_millis(150);

/// Applies `msg` to `state` at monotonic time `now` and returns any effects to run.
///
/// This function is pure: it performs no I/O and never reads the system clock.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn update(state: &mut State, msg: Message, now: Instant) -> Vec<Effect> {
    match msg {
        Message::Started => handle_started(state),
        Message::LibrariesLoaded(_)
        | Message::OpenScriptBrowser
        | Message::ReloadScripts
        | Message::TrustLibrary(_)
        | Message::UntrustLibrary(_)
        | Message::TrustFailed(_)
        | Message::RunScript(_)
        | Message::ScriptRunFinished { .. }
        | Message::ScriptRunFailed { .. }
        | Message::ScriptChecked { .. }
        | Message::ScriptSaved { .. }
        | Message::ScriptSaveFailed { .. }
        | Message::ApproveScript
        | Message::RevokeApproval
        | Message::ApprovalPrepared(_)
        | Message::ApprovalWritten { .. }
        | Message::ApprovalRevoked { .. }
        | Message::ApprovalFailed(_) => handle_scripts_msg(state, msg, now),
        Message::Quit => {
            state.quit = true;
            if matches!(state.run, RunState::Running { .. }) {
                vec![Effect::Cancel, Effect::Quit]
            } else {
                vec![Effect::Quit]
            }
        }
        Message::Focus(pane) => focus_pane(state, pane),
        Message::Connect(_)
        | Message::Disconnect
        | Message::Connected(_)
        | Message::ConnectFailed(_)
        | Message::Disconnected => handle_conn_lifecycle(state, msg),
        Message::Key(key) => handle_key(state, key, now),
        Message::Tick(tick_now) => {
            let mut effects = flush_expired_pending(state, tick_now);
            effects.extend(flush_dirty_scripts(state, tick_now));
            if !state.quit && matches!(state.conn, Conn::Connected(_)) {
                effects.push(Effect::Tick);
            }
            effects
        }
        Message::LoadSchema | Message::SchemaLoaded(_) | Message::SchemaFailed(_) => {
            handle_schema_lifecycle(state, msg)
        }
        Message::Connections(list_msg) => state
            .connections
            .apply(list_msg)
            .map_or_else(Vec::new, |name| connect_profile(state, &name)),
        Message::Schema(tree_msg) => {
            state.schema.apply(tree_msg);
            Vec::new()
        }
        Message::ConfirmNo => {
            if matches!(state.overlay, Overlay::Confirm(_)) {
                state.overlay = Overlay::None;
            }
            Vec::new()
        }
        Message::Editor(editor_msg) => apply_editor_msg(state, editor_msg, now),
        Message::Tabs(tabs_msg) => {
            leave_vim_insert(state);
            state.editor.apply(tabs_msg);
            Vec::new()
        }
        Message::Run
        | Message::RunSelection
        | Message::RunAtCursor
        | Message::ConfirmRunChoice(_)
        | Message::Cancel
        | Message::RunFinished(_)
        | Message::RunFailed(_) => handle_run_lifecycle(state, msg, now),
        Message::Grid(grid_msg) => handle_grid_msg(state, grid_msg),
        Message::RequestMode(_)
        | Message::ConfirmYes
        | Message::ModeChanged { .. }
        | Message::ModeFailed(_) => handle_mode_lifecycle(state, msg),
        Message::OpenPalette { prefill } => {
            let origin = current_context(state);
            state.overlay = Overlay::Palette(PaletteState::open(&prefill, origin, state));
            Vec::new()
        }
        Message::ToggleVim => {
            state.settings.vim_mode = !state.settings.vim_mode;
            state.set_vim_mode(state.settings.vim_mode);
            vec![Effect::SaveSettings(state.settings.clone())]
        }
        Message::OpenFile(_)
        | Message::FileOpened { .. }
        | Message::FileError { .. }
        | Message::PathCompletions { .. }
        | Message::SaveScript(_)
        | Message::Help(_) => handle_file_or_stub_msg(state, msg),
        Message::ExportCsv { .. } | Message::ExportDone { .. } | Message::ExportFailed { .. } => {
            handle_export_msg(state, msg)
        }
        Message::Set(args) => handle_set(state, &args),
        Message::PaneSearchOpen | Message::PaneSearchNext | Message::PaneSearchPrev => {
            handle_pane_search_msg(state, &msg)
        }
        Message::RunChoicePrev
        | Message::RunChoiceNext
        | Message::RunChoiceConfirm
        | Message::RunChoiceCancel => handle_run_choice_msg(state, &msg, now),
        Message::SetStatus(text) => set_status(state, text),
        Message::Yank { .. } => handle_yank(state, msg),
        Message::PasteClipboard(paste) => vec![Effect::ClipboardGet { paste }],
        Message::ClipboardText { text, paste } => handle_clipboard_text(state, text, paste, now),
        Message::ClipboardFailed { paste } => handle_clipboard_failed(state, paste, now),
        Message::ReplayVimKeys(keys) => replay_vim_keys(state, keys, now),
        Message::Ex(cmd) => handle_ex(state, &cmd, now),
        Message::OpenHistory => vec![Effect::LoadHistory],
        Message::HistoryLoaded(entries) => {
            state.overlay = Overlay::History(HistoryOverlayState::new(entries));
            Vec::new()
        }
    }
}

fn handle_started(state: &mut State) -> Vec<Effect> {
    state.scripts.loading = true;
    let mut effects = vec![Effect::LoadLibraries];
    if let Some(name) = state.initial_connection.clone() {
        effects.extend(connect_profile(state, &name));
    }
    effects
}

fn handle_scripts_msg(state: &mut State, msg: Message, now: Instant) -> Vec<Effect> {
    match msg {
        Message::LibrariesLoaded(libs) => {
            state.scripts.approvals = all_effective_approvals(&libs);
            state.scripts.libraries = libs;
            state.scripts.loading = false;
            Vec::new()
        }
        Message::OpenScriptBrowser => {
            state.overlay = Overlay::ScriptBrowser(ScriptBrowserState::open(state));
            Vec::new()
        }
        Message::ReloadScripts => {
            state.scripts.loading = true;
            vec![Effect::LoadLibraries]
        }
        Message::TrustLibrary(label) => {
            crate::scripts::trust::open_trust_review(state, &label);
            Vec::new()
        }
        Message::UntrustLibrary(target) => crate::scripts::trust::request_untrust(state, &target),
        Message::TrustFailed(err) => {
            state.status.set_error(err);
            Vec::new()
        }
        Message::RunScript(arg) => {
            let fx = crate::scripts::varform::open_or_run(state, arg.as_deref(), now);
            clear_approval_if_script_started(state, &fx);
            fx
        }
        Message::ScriptRunFinished { outcome, .. } => {
            state.run = RunState::Idle;
            let badge = outcome.approval.as_ref().map(ApprovalBadge::from_approval);
            state.grid.set_results(outcome);
            state.status.clear();
            state.status.approval = badge;
            Vec::new()
        }
        Message::ScriptRunFailed { error, .. } => {
            state.run = RunState::Idle;
            state.grid.error = Some(error.clone());
            state.status.approval = None;
            state.status.set_error(error);
            Vec::new()
        }
        Message::ScriptChecked { tab, check } => {
            if let Some(t) = state.editor.tabs.iter_mut().find(|t| t.id == tab)
                && t.dirty_since.is_none()
            {
                t.check = check;
            }
            Vec::new()
        }
        Message::ScriptSaved { tab, id } => {
            state.status.set_info(format!("saved {id}"));
            state.scripts.loading = true;
            let mut effects = vec![Effect::LoadLibraries];
            if let Some(t) = state.editor.tabs.iter_mut().find(|t| t.id == tab) {
                t.dirty_since = None;
                if let TabOrigin::Script { approved_fps, .. } = &t.origin {
                    effects.push(Effect::CheckScript {
                        tab,
                        text: t.editor.buffer.text(),
                        approved_fps: approved_fps.clone(),
                    });
                }
            }
            effects
        }
        Message::ScriptSaveFailed { error, .. } | Message::ApprovalFailed(error) => {
            state.status.set_error(error);
            Vec::new()
        }
        Message::ApproveScript => crate::scripts::approve::request(state, true),
        Message::RevokeApproval => crate::scripts::approve::request(state, false),
        Message::ApprovalPrepared(ap) => {
            state.overlay = Overlay::Approve(ap);
            Vec::new()
        }
        Message::ApprovalWritten { lib_dir, shared } => {
            let name = state
                .scripts
                .libraries
                .iter()
                .find(|x| x.lib.dir == lib_dir)
                .map_or("library", |x| x.lib.label.as_str());
            let m = shared
                .then(|| format!("approval written — run :trust-library {name} to activate it"));
            crate::scripts::approve::reload_and_check(
                state,
                m.unwrap_or_else(|| "approval written".into()),
            )
        }
        Message::ApprovalRevoked { removed } => {
            let u = ["approvals", "approval"][usize::from(removed == 1)];
            crate::scripts::approve::reload_and_check(state, format!("revoked {removed} {u}"))
        }
        _ => Vec::new(),
    }
}

fn handle_ex(state: &mut State, cmd: &ExCommand, now: Instant) -> Vec<Effect> {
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

fn handle_file_or_stub_msg(state: &mut State, msg: Message) -> Vec<Effect> {
    match msg {
        Message::OpenFile(path) => vec![Effect::OpenFile(path)],
        Message::FileOpened { path, text } => {
            let title = path
                .file_name()
                .and_then(OsStr::to_str)
                .map_or_else(|| path.to_string_lossy().into_owned(), str::to_owned);
            let _ = state.open_tab(title, text, TabOrigin::File(path));
            Vec::new()
        }
        Message::FileError { error, .. } => {
            state.status.set_error(error);
            Vec::new()
        }
        Message::PathCompletions { prefix, entries } => {
            handle_path_completions(state, &prefix, entries);
            Vec::new()
        }
        Message::SaveScript(arg) => handle_save_script(state, arg.as_deref()),
        Message::Help(topic) => {
            let (title, body) = help_overlay(topic.as_deref());
            state.overlay = Overlay::Info { title, body };
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn handle_save_script(state: &mut State, arg: Option<&str>) -> Vec<Effect> {
    const NEEDS_NAME: &str = "save-script needs a name, e.g. :w personal/report.sql";
    let tab = &state.editor.tabs[state.editor.active];
    let tab_id = tab.id;
    let text = tab.editor.buffer.text();

    let target = match arg.map(str::trim).filter(|s| !s.is_empty()) {
        None => match &tab.origin {
            TabOrigin::Script { id, path, .. } => resolve_script_tab_target(state, id, path),
            TabOrigin::Scratch | TabOrigin::File(_) => Err(NEEDS_NAME.to_owned()),
        },
        Some(raw) => resolve_named_script_target(state, raw, NEEDS_NAME),
    };

    match target {
        Ok((lib_dir, rel)) => vec![Effect::SaveScript {
            lib_dir,
            rel,
            text,
            tab: tab_id,
        }],
        Err(err) => {
            state.status.set_error(err);
            Vec::new()
        }
    }
}

fn resolve_script_tab_target(
    state: &State,
    id: &str,
    path: &Path,
) -> Result<(PathBuf, PathBuf), String> {
    if let Some((lib, script)) = state.scripts.find(id) {
        let rel = script
            .path
            .strip_prefix(&lib.lib.dir)
            .or_else(|_| path.strip_prefix(&lib.lib.dir))
            .map_or_else(
                |_| {
                    let stem = id.split_once('/').map_or(id, |(_, rest)| rest);
                    PathBuf::from(format!("{stem}.sql"))
                },
                Path::to_path_buf,
            );
        return Ok((lib.lib.dir.clone(), rel));
    }
    for lib in &state.scripts.libraries {
        if let Ok(rel) = path.strip_prefix(&lib.lib.dir) {
            return Ok((lib.lib.dir.clone(), rel.to_path_buf()));
        }
    }
    Err(format!("library for `{id}` is not loaded"))
}

fn resolve_named_script_target(
    state: &State,
    raw: &str,
    usage: &str,
) -> Result<(PathBuf, PathBuf), String> {
    let Some((label, rel_raw)) = raw.split_once('/') else {
        return Err(usage.to_owned());
    };
    if label.is_empty() || rel_raw.is_empty() || rel_raw.ends_with('/') {
        return Err(usage.to_owned());
    }
    let Some(lib) = state
        .scripts
        .libraries
        .iter()
        .find(|l| l.lib.label == label)
    else {
        return Err(format!("unknown library `{label}`"));
    };
    let rel = if Path::new(rel_raw).extension() == Some(OsStr::new("sql")) {
        PathBuf::from(rel_raw)
    } else {
        PathBuf::from(format!("{rel_raw}.sql"))
    };
    Ok((lib.lib.dir.clone(), rel))
}

fn help_overlay(topic: Option<&str>) -> (String, String) {
    match topic.map(str::trim) {
        Some("patterns") => (
            "Help: patterns".to_owned(),
            "Ex patterns (:s, :g, :v) match literal text.\n\
             Specials: ^ (line start), $ (line end), \\ (escape next char).\n\
             Replacement: & is the whole match, \\& is literal &.\n\
             Flags: g (all in line), c (confirm), i (ignore case), I (match case).\n\
             Other regex syntax (.*, \\(, \\{) is matched literally.\n\
             See docs/palette.md for full details."
                .to_owned(),
        ),
        Some("export") => (
            "Help: export".to_owned(),
            "Export runs :export csv <path> (:export! overwrites an existing file).\n\
             Format: RFC 4180 CSV with header row and \\n endings.\n\
             NULL is empty unquoted; empty string is \"\"; bytes use \\x lowercase hex.\n\
             No formula-injection prefixing is applied (data fidelity first).\n\
             Files are written with mode 0600 on Unix.\n\
             See docs/palette.md for full details."
                .to_owned(),
        ),
        Some("modes") => (
            "Help: modes".to_owned(),
            format!(
                "{}\n\nSee docs/scripts.md and SECURITY.md for full details.",
                crate::scripts::SAFEGUARD_NOTICE
            ),
        ),
        _ => (
            "Help".to_owned(),
            "Command palette: Ctrl+Shift+P (or Ctrl+P) in any mode.\n\
             Command line: type : in Normal/Visual mode, or start the palette query with :.\n\
             Topics: :help patterns, :help export, :help modes.\n\
             Settings: :set <opt> (see docs/settings.md). Keys: docs/keymap.md.\n\
             Access modes are application safeguards, not database permissions.\n\
             Full command reference: docs/palette.md."
                .to_owned(),
        ),
    }
}

fn handle_set(state: &mut State, args: &[String]) -> Vec<Effect> {
    let (next, reply) = match crate::settings::apply_set(&state.settings, args) {
        Ok(res) => res,
        Err(err) => {
            state.status.set_error(err.to_string());
            return Vec::new();
        }
    };
    let old = std::mem::replace(&mut state.settings, next);
    let changed = state.settings != old;
    let idle_changed = state.settings.idle_revert_minutes != old.idle_revert_minutes;
    if state.settings.vim_mode != old.vim_mode {
        state.set_vim_mode(state.settings.vim_mode);
    }
    state.vim_options = state.settings.vim;
    state.idle_revert = Duration::from_mins(u64::from(state.settings.idle_revert_minutes));
    if let Some(text) = reply {
        state.status.set_info(text);
    }
    let mut effects = Vec::new();
    if idle_changed {
        effects.push(Effect::SetIdleRevert(state.idle_revert));
    }
    if changed {
        effects.push(Effect::SaveSettings(state.settings.clone()));
    }
    effects
}

fn handle_export_msg(state: &mut State, msg: Message) -> Vec<Effect> {
    match msg {
        Message::ExportCsv { path, overwrite } => {
            if let Some(tab) = state.grid.active_tab() {
                vec![Effect::WriteExport {
                    path,
                    contents: crate::export::to_csv(&tab.result),
                    overwrite,
                }]
            } else {
                state.status.set_error("nothing to export");
                Vec::new()
            }
        }
        Message::ExportDone { path, rows } => {
            let unit = if rows == 1 { "row" } else { "rows" };
            state
                .status
                .set_info(format!("exported {rows} {unit} to {}", path.display()));
            Vec::new()
        }
        Message::ExportFailed { error, .. } => {
            state.status.set_error(error);
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn replay_vim_keys(state: &mut State, keys: Vec<Key>, now: Instant) -> Vec<Effect> {
    if !state.vim_mode() || keys.is_empty() {
        return Vec::new();
    }
    state.editor.current_mut().apply(EditorMsg::BeginUndoGroup);
    state.vim.set_replaying(true);
    let mut effects = Vec::new();
    for key in keys {
        if let VimOutcome::Handled(msgs) = vim::handle(
            &mut state.vim,
            &state.editor.current().buffer,
            key,
            &state.vim_options,
        ) {
            for m in msgs {
                effects.extend(update(state, m, now));
            }
        }
        if state.vim.is_idle_normal() {
            break;
        }
    }
    state.vim.set_replaying(false);
    if !state.vim.is_idle_normal() {
        leave_vim_insert(state);
    }
    state.editor.current_mut().apply(EditorMsg::EndUndoGroup);
    effects
}

fn handle_yank(state: &mut State, msg: Message) -> Vec<Effect> {
    let Message::Yank {
        text,
        kind,
        register,
        is_yank,
    } = msg
    else {
        return Vec::new();
    };
    state.vim.registers_mut().set(
        register,
        Register {
            text: text.clone(),
            kind,
        },
    );
    let copy = register == '+'
        || match state.vim_options.use_system_clipboard {
            ClipboardPolicy::Always => true,
            ClipboardPolicy::OnYank => is_yank,
            ClipboardPolicy::Never => false,
        };
    if copy {
        vec![Effect::ClipboardSet(text)]
    } else {
        Vec::new()
    }
}

fn handle_clipboard_text(
    state: &mut State,
    text: String,
    paste: PasteSpec,
    now: Instant,
) -> Vec<Effect> {
    let kind = if text.ends_with('\n') {
        RegisterKind::Linewise
    } else {
        RegisterKind::Charwise
    };
    let reg = Register { text, kind };
    apply_register_put(state, &reg, paste, now)
}

fn handle_clipboard_failed(
    state: &mut State,
    paste: Option<PasteSpec>,
    now: Instant,
) -> Vec<Effect> {
    state.status.set_info(CLIPBOARD_UNAVAILABLE_MSG);
    if let Some(spec) = paste
        && let Some(reg) = state.vim.registers().get('"').cloned()
    {
        return apply_register_put(state, &reg, spec, now);
    }
    Vec::new()
}

fn apply_register_put(
    state: &mut State,
    reg: &Register,
    paste: PasteSpec,
    now: Instant,
) -> Vec<Effect> {
    let msgs = vim::apply_put_register(
        &state.editor.current().buffer,
        reg,
        paste.before,
        paste.count,
    );
    let mut effects = Vec::new();
    for m in msgs {
        effects.extend(update(state, m, now));
    }
    effects
}

fn apply_editor_msg(state: &mut State, msg: crate::editor::EditorMsg, now: Instant) -> Vec<Effect> {
    use crate::editor::EditorMsg::{Redo, Undo};
    let edited = is_editor_buffer_edit(&msg);
    let clamp =
        state.vim_mode() && state.vim.mode() == VimMode::Normal && matches!(msg, Undo(_) | Redo(_));
    state.editor.current_mut().apply(msg);
    if clamp {
        let b = &mut state.editor.current_mut().buffer;
        let cur = b.cursor();
        let c = vim::motion::clamp_normal_cursor(b, b.char_to_line(cur), cur);
        b.set_cursor(c, None);
    }
    if edited {
        mark_active_tab_edited(state, now);
    }
    Vec::new()
}

const fn is_editor_buffer_edit(msg: &EditorMsg) -> bool {
    matches!(
        msg,
        EditorMsg::Insert(_)
            | EditorMsg::Newline
            | EditorMsg::Tab
            | EditorMsg::Backspace
            | EditorMsg::Delete
            | EditorMsg::Cut
            | EditorMsg::Paste
            | EditorMsg::Undo(_)
            | EditorMsg::Redo(_)
            | EditorMsg::Edit(_)
    )
}

fn clear_approval_if_script_started(state: &mut State, effects: &[Effect]) {
    if effects
        .iter()
        .any(|e| matches!(e, Effect::RunScript { .. }))
    {
        state.status.approval = None;
    }
}

fn mark_active_tab_edited(state: &mut State, now: Instant) {
    state.status.approval = None;
    let tab = &mut state.editor.tabs[state.editor.active];
    if matches!(tab.origin, TabOrigin::Script { .. }) {
        tab.dirty_since = Some(now);
    }
}

fn flush_dirty_scripts(state: &mut State, now: Instant) -> Vec<Effect> {
    let mut effects = Vec::new();
    for tab in &mut state.editor.tabs {
        if let Some(since) = tab.dirty_since
            && now.saturating_duration_since(since) >= SCRIPT_CHECK_DEBOUNCE
        {
            tab.dirty_since = None;
            let approved_fps = match &tab.origin {
                TabOrigin::Script { approved_fps, .. } => approved_fps.clone(),
                TabOrigin::Scratch | TabOrigin::File(_) => continue,
            };
            effects.push(Effect::CheckScript {
                tab: tab.id,
                text: tab.editor.buffer.text(),
                approved_fps,
            });
        }
    }
    effects
}

fn handle_grid_msg(state: &mut State, msg: GridMsg) -> Vec<Effect> {
    let yanked = match msg {
        GridMsg::YankCell => {
            if state
                .grid
                .active_tab()
                .is_some_and(|t| t.visual_anchor.is_some())
            {
                state.grid.yank_selection()
            } else {
                state.grid.yank_cell()
            }
        }
        GridMsg::YankRow => state.grid.yank_row(),
        GridMsg::YankSelection => state.grid.yank_selection(),
        other => {
            state.grid.apply(other);
            return Vec::new();
        }
    };
    yanked.map_or_else(Vec::new, |(text, kind)| {
        handle_yank(
            state,
            Message::Yank {
                text,
                kind,
                register: '"',
                is_yank: true,
            },
        )
    })
}

fn focus_pane(state: &mut State, pane: Focus) -> Vec<Effect> {
    if state.focus == Focus::Editor && pane != Focus::Editor {
        leave_vim_insert(state);
    }
    if state.pane_search.as_ref().is_some_and(|s| s.focus != pane) {
        state.pane_search = None;
    }
    state.focus = pane;
    Vec::new()
}

fn set_status(state: &mut State, text: String) -> Vec<Effect> {
    state.status.set_info(text);
    Vec::new()
}

fn leave_vim_insert(state: &mut State) {
    if let Some(Message::Editor(editor_msg)) = state.vim.leave_insert() {
        state.editor.current_mut().apply(editor_msg);
    }
}

fn clear_pending(state: &mut State) -> Option<(CommandId, Args)> {
    state.pending_keys.clear();
    state.pending_since = None;
    state.pending_fallback.take()
}

fn flush_expired_pending(state: &mut State, now: Instant) -> Vec<Effect> {
    let expired = state
        .pending_since
        .is_some_and(|since| now.saturating_duration_since(since) >= KEY_SEQUENCE_TIMEOUT);
    if !expired {
        return Vec::new();
    }
    clear_pending(state).map_or_else(Vec::new, |(cmd, args)| {
        dispatch_command(state, cmd, &args, now)
    })
}

fn current_context(state: &State) -> Context {
    Context {
        focus: state.focus,
        overlay: state.overlay_kind(),
        vim: state.vim_mode().then(|| state.vim.mode()),
        connected: matches!(state.conn, Conn::Connected(_)),
    }
}

fn apply_resolution(
    state: &mut State,
    seq: &[Key],
    key: Key,
    now: Instant,
    effects: &mut Vec<Effect>,
) -> bool {
    let ctx = current_context(state);
    match state.keymap.resolve_for_app(state.app, &ctx, seq) {
        Resolution::Command(cmd, args) => {
            let _ = clear_pending(state);
            effects.extend(dispatch_command(state, cmd, &args, now));
        }
        Resolution::Ambiguous(cmd, args) => {
            state.pending_keys.push(key);
            state.pending_since = Some(now);
            state.pending_fallback = Some((cmd, args));
        }
        Resolution::Pending => {
            state.pending_keys.push(key);
            state.pending_since = Some(now);
        }
        Resolution::Unbound => return false,
    }
    true
}

#[allow(clippy::too_many_lines)]
fn handle_key(state: &mut State, key: Key, now: Instant) -> Vec<Effect> {
    let mut effects = flush_expired_pending(state, now);
    if matches!(state.overlay, Overlay::ScriptBrowser(_)) {
        handle_script_browser_key(state, key);
        return effects;
    }
    if matches!(state.overlay, Overlay::Palette(_)) {
        effects.extend(handle_palette_key(state, key, now));
        return effects;
    }
    if matches!(state.overlay, Overlay::SubstituteConfirm(_)) {
        handle_substitute_confirm_key(state, key);
        return effects;
    }
    if matches!(state.overlay, Overlay::Trust(_)) {
        effects.extend(crate::scripts::trust::handle_trust_key(state, key));
        return effects;
    }
    if matches!(state.overlay, Overlay::VarForm(_)) {
        let fx = crate::scripts::varform::handle_key(state, key, now);
        clear_approval_if_script_started(state, &fx);
        effects.extend(fx);
        return effects;
    }
    if matches!(state.overlay, Overlay::History(_)) {
        crate::history::handle_key(state, key);
        return effects;
    }
    if matches!(state.overlay, Overlay::Approve(_)) {
        effects.extend(crate::scripts::approve::handle_key(state, key));
        return effects;
    }
    if matches!(state.overlay, Overlay::Info { .. }) {
        if matches!(key.code, KeyCode::Esc | KeyCode::Enter)
            || key == Key::plain(KeyCode::Char('q'))
        {
            state.overlay = Overlay::None;
        }
        return effects;
    }
    if !state.pending_keys.is_empty() {
        let mut seq = state.pending_keys.clone();
        seq.push(key);
        if apply_resolution(state, &seq, key, now, &mut effects) {
            return effects;
        }
        if let Some((cmd, args)) = clear_pending(state) {
            effects.extend(dispatch_command(state, cmd, &args, now));
        }
    }
    if state.overlay_kind() == OverlayKind::None
        && state.pane_search.as_ref().is_some_and(|s| s.input_active)
    {
        if vim::is_global_chord(key) {
            state.pane_search = None;
        } else {
            handle_pane_search_input(state, key);
            return effects;
        }
    }
    if state.overlay_kind() == OverlayKind::None
        && state.focus == Focus::Grid
        && state.vim_mode()
        && state
            .grid
            .active_tab()
            .is_some_and(|t| t.visual_anchor.is_some())
    {
        if key == Key::plain(KeyCode::Char('y')) {
            effects.extend(handle_grid_msg(state, GridMsg::YankSelection));
            return effects;
        }
        if key == Key::plain(KeyCode::Esc) {
            if let Some(t) = state.grid.active_tab_mut() {
                t.visual_anchor = None;
            }
            return effects;
        }
    }
    if state.overlay_kind() == OverlayKind::None && state.focus == Focus::Editor {
        if state.vim_mode() || state.vim.is_searching() {
            if let VimOutcome::Handled(msgs) = vim::handle(
                &mut state.vim,
                &state.editor.current().buffer,
                key,
                &state.vim_options,
            ) {
                for m in msgs {
                    effects.extend(update(state, m, now));
                }
                return effects;
            }
        } else if key == Key::ctrl('f') {
            state.vim.begin_search(
                vim::SearchDir::Forward,
                state.editor.current().buffer.cursor(),
            );
            return effects;
        }
    }
    if !apply_resolution(state, &[key], key, now, &mut effects)
        && state.overlay_kind() == OverlayKind::None
        && state.focus == Focus::Editor
        && !state.vim_mode()
        && let Some(editor_msg) = keymap::editor_key(key)
    {
        effects.extend(update(state, Message::Editor(editor_msg), now));
    }
    effects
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

fn handle_substitute_confirm_key(state: &mut State, key: Key) {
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
    state.vim.set_replaying(true);
    let mut effects = Vec::new();
    for &key in keys {
        if let VimOutcome::Handled(msgs) = vim::handle(
            &mut state.vim,
            &state.editor.current().buffer,
            key,
            &state.vim_options,
        ) {
            for m in msgs {
                effects.extend(update(state, m, now));
            }
        }
    }
    state.vim.set_replaying(false);
    if !state.vim.is_idle_normal() {
        leave_vim_insert(state);
    }
    effects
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

fn handle_script_browser_key(state: &mut State, key: Key) {
    let is_up = key.code == KeyCode::Up || key == Key::ctrl('p');
    let is_down = key.code == KeyCode::Down || key == Key::ctrl('n');
    let is_printable = !key.mods.ctrl && !key.mods.alt && !key.mods.super_;
    if key.code == KeyCode::Esc {
        state.overlay = Overlay::None;
        return;
    }
    if is_up || is_down {
        if let Overlay::ScriptBrowser(ref mut browser) = state.overlay {
            if is_up {
                browser.move_up();
            } else {
                browser.move_down();
            }
        }
        return;
    }
    match key.code {
        KeyCode::Enter => handle_script_browser_enter(state),
        KeyCode::Backspace => {
            if let Overlay::ScriptBrowser(ref mut browser) = state.overlay
                && browser.query.pop().is_some()
            {
                browser.refresh(&state.scripts.libraries);
            }
        }
        KeyCode::Char(ch) if is_printable && !ch.is_control() => {
            if let Overlay::ScriptBrowser(ref mut browser) = state.overlay {
                browser.query.push(ch);
                browser.refresh(&state.scripts.libraries);
            }
        }
        _ => {}
    }
}

fn handle_script_browser_enter(state: &mut State) {
    let entry = match &state.overlay {
        Overlay::ScriptBrowser(browser) => {
            let all = browser::entries(state);
            browser.selected_entry(&all).map(|e| {
                (
                    e.script.id.clone(),
                    e.script.path.clone(),
                    e.script.file.clone(),
                )
            })
        }
        _ => None,
    };
    let Some((id, path, file)) = entry else {
        return;
    };
    match file {
        Ok(parsed) => {
            let text = browser::script_text(&parsed);
            let approved_fps = browser::matching_approved_fps(&text, state);
            let origin = TabOrigin::Script {
                id: id.clone(),
                path,
                approved_fps,
            };
            let _ = state.open_tab(id, text, origin);
            state.overlay = Overlay::None;
        }
        Err(error) => state.status.set_error(format!("{id}: {error}")),
    }
}

fn handle_palette_key(state: &mut State, key: Key, now: Instant) -> Vec<Effect> {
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

fn handle_path_completions(state: &mut State, prefix: &str, entries: Vec<String>) {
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
                if let Overlay::Palette(ref mut p) = state.overlay {
                    p.error = Some(format!("`{name}` is not available in this context"));
                }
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
                    if let Overlay::Palette(ref mut p) = state.overlay {
                        p.error = Some(err.to_string());
                    }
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
            if let Overlay::Palette(ref mut p) = state.overlay {
                p.error = Some(err.to_string());
            }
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
                if let Overlay::Palette(ref mut p) = state.overlay {
                    p.error = Some(ex::ExError::NeedsVim("normal").to_string());
                }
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
            if let Overlay::Palette(ref mut p) = state.overlay {
                p.error = Some(err.to_string());
            }
            Vec::new()
        }
    }
}

fn dispatch_command(state: &mut State, cmd: CommandId, args: &Args, now: Instant) -> Vec<Effect> {
    match command::to_message(cmd, args) {
        Ok(msg) => update(state, msg, now),
        Err(err) => {
            state.status.set_error(err.to_string());
            Vec::new()
        }
    }
}

fn handle_pane_search_msg(state: &mut State, msg: &Message) -> Vec<Effect> {
    match msg {
        Message::PaneSearchOpen
            if matches!(
                state.focus,
                Focus::Connections | Focus::Schema | Focus::Grid
            ) =>
        {
            state.pane_search = Some(PaneSearch {
                focus: state.focus,
                pattern: String::new(),
                input_active: true,
                matches: Vec::new(),
                current: 0,
            });
        }
        Message::PaneSearchNext => step_pane_search(state, true),
        Message::PaneSearchPrev => step_pane_search(state, false),
        _ => {}
    }
    Vec::new()
}

fn handle_run_choice_msg(state: &mut State, msg: &Message, now: Instant) -> Vec<Effect> {
    if let Overlay::RunChoice(ref mut choice) = state.overlay {
        match msg {
            Message::RunChoicePrev | Message::RunChoiceNext => {
                choice.selected = (choice.selected + 1) % 2;
            }
            Message::RunChoiceConfirm => {
                let c = if choice.selected == 0 {
                    RunChoice::Single
                } else {
                    RunChoice::Sequence
                };
                return update(state, Message::ConfirmRunChoice(c), now);
            }
            Message::RunChoiceCancel => state.overlay = Overlay::None,
            _ => {}
        }
    }
    Vec::new()
}

fn handle_pane_search_input(state: &mut State, key: Key) {
    if key.mods.ctrl {
        return;
    }
    match key.code {
        KeyCode::Esc => {
            state.pane_search = None;
        }
        KeyCode::Enter => {
            if let Some(ps) = &mut state.pane_search {
                ps.input_active = false;
            }
        }
        KeyCode::Backspace => {
            if let Some(ps) = &mut state.pane_search {
                ps.pattern.pop();
            }
            refresh_pane_search(state);
        }
        KeyCode::Char(ch) if !ch.is_control() => {
            if let Some(ps) = &mut state.pane_search {
                ps.pattern.push(ch);
            }
            refresh_pane_search(state);
        }
        _ => {}
    }
}

fn refresh_pane_search(state: &mut State) {
    let Some((focus, pattern)) = state
        .pane_search
        .as_ref()
        .map(|ps| (ps.focus, ps.pattern.to_lowercase()))
    else {
        return;
    };
    let matches = if pattern.is_empty() {
        Vec::new()
    } else {
        match focus {
            Focus::Connections => state
                .connections
                .profiles
                .iter()
                .enumerate()
                .filter_map(|(i, p)| p.name.to_lowercase().contains(&pattern).then_some(i))
                .collect(),
            Focus::Schema => state
                .schema
                .rows()
                .iter()
                .enumerate()
                .filter_map(|(i, r)| r.label.to_lowercase().contains(&pattern).then_some(i))
                .collect(),
            Focus::Grid => state.grid.matching_rows(&pattern),
            Focus::Editor => Vec::new(),
        }
    };
    let first = matches.first().copied();
    if let Some(ps) = &mut state.pane_search {
        ps.matches = matches;
        ps.current = 0;
    }
    if let Some(row) = first {
        jump_pane_row(state, focus, row);
    }
}

fn step_pane_search(state: &mut State, forward: bool) {
    let target = state.pane_search.as_mut().and_then(|ps| {
        if ps.focus != state.focus || ps.matches.is_empty() {
            return None;
        }
        ps.current = if forward {
            (ps.current + 1) % ps.matches.len()
        } else {
            ps.current.checked_sub(1).unwrap_or(ps.matches.len() - 1)
        };
        Some((ps.focus, ps.matches[ps.current]))
    });
    if let Some((focus, row)) = target {
        jump_pane_row(state, focus, row);
    }
}

fn jump_pane_row(state: &mut State, focus: Focus, row: usize) {
    match focus {
        Focus::Connections => {
            if !state.connections.profiles.is_empty() {
                state.connections.selected = row.min(state.connections.profiles.len() - 1);
            }
        }
        Focus::Schema => {
            let len = state.schema.rows().len();
            if len > 0 {
                state.schema.selected = row.min(len - 1);
            }
        }
        Focus::Grid => state.grid.jump_to_row(row),
        Focus::Editor => {}
    }
}

fn handle_conn_lifecycle(state: &mut State, msg: Message) -> Vec<Effect> {
    match msg {
        Message::Connect(name) => connect_profile(state, &name),
        Message::Disconnect => match state.conn {
            Conn::Disconnected => Vec::new(),
            Conn::Connecting { .. } | Conn::Connected(_) => vec![Effect::Disconnect],
        },
        Message::Connected(info) => {
            state.conn = Conn::Connected(info);
            state.schema.loading = true;
            state.status.approval = None;
            state.status.clear();
            vec![Effect::LoadSchema]
        }
        Message::ConnectFailed(err) => {
            state.conn = Conn::Disconnected;
            state.status.set_error(err);
            Vec::new()
        }
        Message::Disconnected => {
            state.conn = Conn::Disconnected;
            state.run = RunState::Idle;
            state.schema.clear();
            state.status.approval = None;
            if matches!(state.overlay, Overlay::Confirm(_)) {
                state.overlay = Overlay::None;
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn connect_profile(state: &mut State, name: &str) -> Vec<Effect> {
    let Some(profile) = state
        .connections
        .profiles
        .iter()
        .find(|p| p.name == name)
        .cloned()
    else {
        state
            .status
            .set_error(format!("connection profile `{name}` not found"));
        return Vec::new();
    };

    state.conn = Conn::Connecting {
        profile: profile.name.clone(),
    };
    state.status.clear();
    vec![Effect::Connect { profile }]
}

fn handle_schema_lifecycle(state: &mut State, msg: Message) -> Vec<Effect> {
    match msg {
        Message::LoadSchema if matches!(state.conn, Conn::Connected(_)) => {
            state.schema.loading = true;
            vec![Effect::LoadSchema]
        }
        Message::SchemaLoaded(tree) => {
            state.schema.set_tree(tree);
            Vec::new()
        }
        Message::SchemaFailed(err) => {
            state.schema.loading = false;
            state.status.set_error(err);
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn dialect_of(conn: &Conn) -> Option<&str> {
    match conn {
        Conn::Connected(info) => Some(info.driver.as_str()),
        Conn::Disconnected | Conn::Connecting { .. } => None,
    }
}

fn start_run(state: &mut State, text: String, now: Instant) -> Vec<Effect> {
    state.run = RunState::Running { started: now };
    state.status.approval = None;
    state.status.clear();
    let opts = ExecOpts {
        max_rows: state.settings.max_rows,
    };
    vec![Effect::RunAdhoc { text, opts }]
}

fn run_checked(state: &mut State, text: String, now: Instant) -> Vec<Effect> {
    if split_spans(dialect_of(&state.conn), &text).is_empty() {
        state.status.set_info("nothing to run");
        Vec::new()
    } else {
        start_run(state, text, now)
    }
}

fn handle_run_lifecycle(state: &mut State, msg: Message, now: Instant) -> Vec<Effect> {
    let running = matches!(state.run, RunState::Running { .. });
    match msg {
        Message::Run | Message::RunSelection | Message::RunAtCursor if running => {
            state.status.set_warn(ALREADY_RUNNING_MSG);
            Vec::new()
        }
        Message::Run => run_checked(state, state.editor.current().buffer.text(), now),
        Message::RunSelection => {
            if let Some(sel) = state.editor.current().selected_text() {
                run_checked(state, sel, now)
            } else {
                state.status.set_info("no text selected");
                Vec::new()
            }
        }
        Message::RunAtCursor => handle_run_at_cursor(state, now),
        Message::ConfirmRunChoice(choice) => {
            let Overlay::RunChoice(rc) = std::mem::take(&mut state.overlay) else {
                return Vec::new();
            };
            if running {
                state.status.set_warn(ALREADY_RUNNING_MSG);
                return Vec::new();
            }
            let text = if choice == RunChoice::Single {
                rc.single
            } else {
                rc.sequence
            };
            start_run(state, text, now)
        }
        Message::Cancel if running => {
            state.status.set_info("cancelling query…");
            vec![Effect::Cancel]
        }
        Message::Cancel => {
            state.status.set_info("no query is running");
            Vec::new()
        }
        Message::RunFinished(outcome) => {
            state.run = RunState::Idle;
            state.grid.set_results(outcome);
            state.status.clear();
            Vec::new()
        }
        Message::RunFailed(err) => {
            state.run = RunState::Idle;
            state.grid.error = Some(err.clone());
            state.status.approval = None;
            state.status.set_error(err);
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn handle_run_at_cursor(state: &mut State, now: Instant) -> Vec<Effect> {
    if let Some(sel) = state.editor.current().selected_text() {
        return run_checked(state, sel, now);
    }
    let text = state.editor.current().buffer.text();
    let spans = split_spans(dialect_of(&state.conn), &text);
    match spans.as_slice() {
        [] => {
            state.status.set_info("nothing to run");
            Vec::new()
        }
        [only] => start_run(state, text[only.start..only.end].to_owned(), now),
        spans => {
            let cur = state.editor.current().buffer.cursor();
            let byte = text.char_indices().nth(cur).map_or(text.len(), |(b, _)| b);
            let single_index = span_at_cursor(&text, spans, byte);
            let sp = spans[single_index];
            state.overlay = Overlay::RunChoice(RunChoiceState {
                single: text[sp.start..sp.end].to_owned(),
                sequence: text,
                single_index,
                total_statements: spans.len(),
                selected: 0,
            });
            Vec::new()
        }
    }
}

fn span_at_cursor(text: &str, spans: &[StatementSpan], byte: usize) -> usize {
    if let Some(i) = spans.iter().position(|s| byte >= s.start && byte <= s.end) {
        return i;
    }
    if let Some(prev) = spans.iter().rposition(|s| s.end < byte)
        && !text[spans[prev].end..byte].contains('\n')
    {
        return prev;
    }
    spans
        .iter()
        .position(|s| s.start > byte)
        .unwrap_or_else(|| spans.len().saturating_sub(1))
}

fn handle_mode_lifecycle(state: &mut State, msg: Message) -> Vec<Effect> {
    match msg {
        Message::RequestMode(to) => handle_request_mode(state, to),
        Message::ConfirmYes => {
            if !matches!(state.overlay, Overlay::Confirm(_)) {
                return Vec::new();
            }
            let Overlay::Confirm(confirm) = std::mem::take(&mut state.overlay) else {
                return Vec::new();
            };
            if state.app == App::Scout && confirm.to != AccessMode::View {
                state.status.set_error(SCOUT_LOCKED_MSG);
                return Vec::new();
            }
            if !matches!(state.conn, Conn::Connected(_)) {
                state.status.set_info("not connected");
                return Vec::new();
            }
            vec![Effect::SwitchMode { to: confirm.to }]
        }
        Message::ModeChanged { mode, reason } => {
            if let Conn::Connected(ref mut info) = state.conn {
                info.mode = mode;
                if matches!(state.overlay, Overlay::Confirm(_)) {
                    state.overlay = Overlay::None;
                }
                match reason {
                    ModeChangeReason::User => {
                        state.status.set_info(format!("Mode switched to {mode}"));
                    }
                    ModeChangeReason::IdleRevert => {
                        state.status.set_info(format!(
                            "Mode reverted to {mode} after {} idle",
                            format_idle_duration(state.idle_revert)
                        ));
                    }
                }
            }
            Vec::new()
        }
        Message::ModeFailed(err) => {
            state.status.set_error(err);
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn handle_request_mode(state: &mut State, to: AccessMode) -> Vec<Effect> {
    if state.app == App::Scout {
        state.status.set_error(SCOUT_LOCKED_MSG);
        return Vec::new();
    }
    let Conn::Connected(info) = &state.conn else {
        state.status.set_info("not connected");
        return Vec::new();
    };
    if to == info.mode {
        state.status.set_info(format!("already in {to} mode"));
        return Vec::new();
    }
    if !to.within(info.max_mode) {
        state.status.set_error(format!(
            "{to} exceeds this connection's {} ceiling",
            info.max_mode
        ));
        return Vec::new();
    }
    if to.within(info.mode) {
        vec![Effect::SwitchMode { to }]
    } else {
        state.overlay = Overlay::Confirm(ConfirmState {
            to,
            connection: info.profile.clone(),
            environment: info.environment.clone(),
        });
        Vec::new()
    }
}
