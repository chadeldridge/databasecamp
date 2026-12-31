//! Single registry of user intents shared by the keymap, palette, and command line.

use std::path::PathBuf;
use std::str::FromStr;

use datagear::AccessMode;
use datapack::guard::App;

use crate::editor::EditorTabsMsg;
use crate::grid::GridMotion;
use crate::message::{GridMsg, ListMsg, Message, TreeMsg};
use crate::state::{Focus, RunChoice};

const GRID_PAGE_ROWS: usize = 20;
const GLOBAL_CTX: &str = "!palette && !confirm && !run_choice";

/// Canonical identifier for a registered application command.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CommandId {
    Palette,
    Connect,
    Disconnect,
    Run,
    RunAtCursor,
    RunSelection,
    Cancel,
    ReloadSchema,
    Mode,
    ToggleVim,
    Focus,
    ExportCsv,
    NewTab,
    CloseTab,
    ReopenTab,
    NextTab,
    PrevTab,
    SelectTab,
    SelectLastTab,
    Quit,
    SaveScript,
    OpenFile,
    Set,
    Help,
    ListMove,
    ListFirst,
    ListLast,
    ListHalfPageDown,
    ListHalfPageUp,
    ListActivate,
    TreeMove,
    TreeFirst,
    TreeLast,
    TreeHalfPageDown,
    TreeHalfPageUp,
    TreeExpand,
    TreeCollapse,
    TreeToggle,
    GridMove,
    GridToggleVisual,
    GridYank,
    GridYankRow,
    GridNextTab,
    GridPrevTab,
    GridSelectTab,
    GridSelectLastTab,
    ConfirmYes,
    ConfirmNo,
    RunChoiceSingle,
    RunChoiceSequence,
    RunChoicePrev,
    RunChoiceNext,
    RunChoiceConfirm,
    RunChoiceCancel,
    PaneSearchOpen,
    PaneSearchNext,
    PaneSearchPrev,
    Scripts,
    ReloadScripts,
    RunScript,
    TrustLibrary,
    UntrustLibrary,
    History,
    ApproveScript,
    RevokeApproval,
}

/// Expected kind for a command argument.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArgKind {
    None,
    Connection,
    Mode,
    FocusTarget,
    ExportFormat,
    /// Zero-based tab index matching [`EditorTabsMsg::Select`] and [`GridMsg::SelectTab`].
    TabIndex,
    Path,
    SetExpr,
    Rest,
    /// Signed row delta for list and tree navigation.
    Delta,
    /// Result grid movement direction name.
    Direction,
}

/// Static specification of a single positional command argument.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ArgSpec {
    pub name: &'static str,
    pub kind: ArgKind,
    pub optional: bool,
}

/// Context requirement describing where a command is normally available.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CommandContext {
    Always,
    Editor,
    Grid,
    Tree,
    Connections,
    Connected,
}

/// Static metadata for a single command in [`REGISTRY`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CommandSpec {
    pub id: CommandId,
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub description: &'static str,
    pub context: CommandContext,
    pub args: &'static [ArgSpec],
    pub bang: bool,
    pub default_bindings: &'static [(&'static str, &'static str)],
    pub scout: bool,
}

/// Parsed arguments supplied when invoking a command.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Args {
    pub bang: bool,
    pub values: Vec<String>,
}

/// Error returned when looking up or validating a command invocation.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum CommandError {
    #[error("unknown command `{0}`")]
    Unknown(String),
    #[error("`{command}` needs {arg}")]
    MissingArg {
        command: &'static str,
        arg: &'static str,
    },
    #[error("`{command}`: invalid {arg} `{value}`")]
    InvalidArg {
        command: &'static str,
        arg: &'static str,
        value: String,
    },
    #[error("`{0}` takes no `!`")]
    NoBang(&'static str),
    #[error("{0}")]
    Unavailable(String),
}

const fn arg(name: &'static str, kind: ArgKind, optional: bool) -> ArgSpec {
    ArgSpec {
        name,
        kind,
        optional,
    }
}

const ARG_CONN: &[ArgSpec] = &[arg("connection", ArgKind::Connection, false)];
const ARG_MODE: &[ArgSpec] = &[arg("mode", ArgKind::Mode, false)];
const ARG_FOCUS: &[ArgSpec] = &[arg("pane", ArgKind::FocusTarget, false)];
const ARG_EXPORT: &[ArgSpec] = &[
    arg("format", ArgKind::ExportFormat, false),
    arg("path", ArgKind::Path, false),
];
const ARG_TAB: &[ArgSpec] = &[arg("index", ArgKind::TabIndex, false)];
const ARG_PATH: &[ArgSpec] = &[arg("path", ArgKind::Path, false)];
const ARG_OPT_PATH: &[ArgSpec] = &[arg("path", ArgKind::Path, true)];
const ARG_SET: &[ArgSpec] = &[arg("expr", ArgKind::SetExpr, true)];
const ARG_HELP: &[ArgSpec] = &[arg("topic", ArgKind::Rest, true)];
const ARG_DELTA: &[ArgSpec] = &[arg("delta", ArgKind::Delta, false)];
const ARG_DIR: &[ArgSpec] = &[arg("direction", ArgKind::Direction, false)];
const ARG_LIB_LABEL: &[ArgSpec] = &[arg("label", ArgKind::Rest, false)];
const ARG_LIB_TARGET: &[ArgSpec] = &[arg("target", ArgKind::Rest, false)];
const ARG_OPT_SCRIPT: &[ArgSpec] = &[arg("script", ArgKind::Rest, true)];

#[allow(clippy::too_many_arguments)]
const fn cmd(
    id: CommandId,
    name: &'static str,
    aliases: &'static [&'static str],
    description: &'static str,
    context: CommandContext,
    args: &'static [ArgSpec],
    bang: bool,
    default_bindings: &'static [(&'static str, &'static str)],
    scout: bool,
) -> CommandSpec {
    CommandSpec {
        id,
        name,
        aliases,
        description,
        context,
        args,
        bang,
        default_bindings,
        scout,
    }
}

/// Every registered command.
#[rustfmt::skip]
pub static REGISTRY: &[CommandSpec] = {
    use CommandContext::{Always, Connected, Connections, Editor, Grid, Tree};
    use CommandId as I;
    &[
        cmd(I::Palette, "palette", &[], "Open the command palette", Always, &[], false, &[(GLOBAL_CTX, "ctrl-shift-p"), (GLOBAL_CTX, "ctrl-p")], true),
        cmd(I::Connect, "connect", &[], "Connect to a saved profile", Always, ARG_CONN, false, &[], true),
        cmd(I::Disconnect, "disconnect", &[], "Disconnect from the active database", Connected, &[], false, &[(GLOBAL_CTX, "alt-d")], true),
        cmd(I::Run, "run", &["r"], "Run the active editor buffer", Always, &[], false, &[(GLOBAL_CTX, "f5")], true),
        cmd(I::RunAtCursor, "run-at-cursor", &[], "Run the selection or statement at cursor", Always, &[], false, &[(GLOBAL_CTX, "ctrl-enter")], true),
        cmd(I::RunSelection, "run-selection", &[], "Run the selected SQL text", Always, &[], false, &[(GLOBAL_CTX, "f6")], true),
        cmd(I::Cancel, "cancel", &[], "Cancel the running query", Always, &[], false, &[(GLOBAL_CTX, "f8")], true),
        cmd(I::ReloadSchema, "reload-schema", &[], "Reload the database schema tree", Connected, &[], false, &[("tree", "ctrl-r"), ("tree", "r")], true),
        cmd(I::Mode, "mode", &[], "Switch session access mode", Always, ARG_MODE, false, &[], false),
        cmd(I::ToggleVim, "toggle-vim", &[], "Toggle modal Vim editing", Always, &[], false, &[], true),
        cmd(I::Focus, "focus", &[], "Focus a workspace pane", Always, ARG_FOCUS, false, &[], true),
        cmd(I::ExportCsv, "export", &[], "Export the active result as CSV", Connected, ARG_EXPORT, true, &[], true),
        cmd(I::NewTab, "new-tab", &[], "Open a new scratch editor tab", Always, &[], false, &[(GLOBAL_CTX, "ctrl-t")], true),
        cmd(I::CloseTab, "close-tab", &["q"], "Close the active editor tab", Always, &[], false, &[(GLOBAL_CTX, "ctrl-w")], true),
        cmd(I::ReopenTab, "reopen-tab", &[], "Reopen the most recently closed tab", Always, &[], false, &[(GLOBAL_CTX, "ctrl-shift-t")], true),
        cmd(I::NextTab, "next-tab", &[], "Switch to the next editor tab", Editor, &[], false, &[("editor", "ctrl-tab"), ("editor", "ctrl-pagedown")], true),
        cmd(I::PrevTab, "prev-tab", &[], "Switch to the previous editor tab", Editor, &[], false, &[("editor", "ctrl-shift-tab"), ("editor", "ctrl-pageup")], true),
        cmd(I::SelectTab, "select-tab", &[], "Select an editor tab by 0-based index", Editor, ARG_TAB, false, &[], true),
        cmd(I::SelectLastTab, "select-last-tab", &[], "Select the last editor tab", Editor, &[], false, &[("editor", "alt-9")], true),
        cmd(I::Quit, "quit", &["qa"], "Quit the application", Always, &[], false, &[(GLOBAL_CTX, "ctrl-q")], true),
        cmd(I::SaveScript, "save-script", &["w"], "Save the active editor script", Always, ARG_OPT_PATH, false, &[(GLOBAL_CTX, "ctrl-s")], false),
        cmd(I::OpenFile, "open", &["e"], "Open a SQL file in a new tab", Always, ARG_PATH, false, &[(GLOBAL_CTX, "ctrl-o")], true),
        cmd(I::Set, "set", &[], "View or change application settings", Always, ARG_SET, false, &[], true),
        cmd(I::Help, "help", &[], "Show help for commands and options", Always, ARG_HELP, false, &[], true),
        cmd(I::ListMove, "list-move", &[], "Move selection in the connections list", Connections, ARG_DELTA, false, &[], true),
        cmd(I::ListFirst, "list-first", &[], "Select the first connection profile", Connections, &[], false, &[("connections && vim_mode != off", "g g")], true),
        cmd(I::ListLast, "list-last", &[], "Select the last connection profile", Connections, &[], false, &[("connections && vim_mode != off", "G")], true),
        cmd(I::ListHalfPageDown, "list-half-page-down", &[], "Scroll connections list down half a page", Connections, &[], false, &[("connections && vim_mode != off", "ctrl-d")], true),
        cmd(I::ListHalfPageUp, "list-half-page-up", &[], "Scroll connections list up half a page", Connections, &[], false, &[("connections && vim_mode != off", "ctrl-u")], true),
        cmd(I::ListActivate, "list-activate", &[], "Connect to the selected profile", Connections, &[], false, &[("connections", "enter")], true),
        cmd(I::TreeMove, "tree-move", &[], "Move selection in the schema tree", Tree, ARG_DELTA, false, &[], true),
        cmd(I::TreeFirst, "tree-first", &[], "Select the first schema tree row", Tree, &[], false, &[("tree && vim_mode != off", "g g")], true),
        cmd(I::TreeLast, "tree-last", &[], "Select the last schema tree row", Tree, &[], false, &[("tree && vim_mode != off", "G")], true),
        cmd(I::TreeHalfPageDown, "tree-half-page-down", &[], "Scroll schema tree down half a page", Tree, &[], false, &[("tree && vim_mode != off", "ctrl-d")], true),
        cmd(I::TreeHalfPageUp, "tree-half-page-up", &[], "Scroll schema tree up half a page", Tree, &[], false, &[("tree && vim_mode != off", "ctrl-u")], true),
        cmd(I::TreeExpand, "tree-expand", &[], "Expand the selected schema node", Tree, &[], false, &[("tree", "right"), ("tree", "enter")], true),
        cmd(I::TreeCollapse, "tree-collapse", &[], "Collapse the selected schema node", Tree, &[], false, &[("tree", "left")], true),
        cmd(I::TreeToggle, "tree-toggle", &[], "Toggle the selected schema node", Tree, &[], false, &[], true),
        cmd(I::GridMove, "grid-move", &[], "Move the active cell in the result grid", Grid, ARG_DIR, false, &[], true),
        cmd(I::GridToggleVisual, "grid-toggle-visual", &[], "Toggle visual selection in the result grid", Grid, &[], false, &[("grid && vim_mode != off", "v")], true),
        cmd(I::GridYank, "grid-yank", &[], "Yank the active grid cell or selection", Grid, &[], false, &[("grid && vim_mode != off", "y")], true),
        cmd(I::GridYankRow, "grid-yank-row", &[], "Yank the active grid row as TSV", Grid, &[], false, &[("grid && vim_mode != off", "y y")], true),
        cmd(I::GridNextTab, "grid-next-tab", &[], "Switch to the next result tab", Grid, &[], false, &[("grid", "ctrl-tab"), ("grid", "ctrl-pagedown")], true),
        cmd(I::GridPrevTab, "grid-prev-tab", &[], "Switch to the previous result tab", Grid, &[], false, &[("grid", "ctrl-shift-tab"), ("grid", "ctrl-pageup")], true),
        cmd(I::GridSelectTab, "grid-select-tab", &[], "Select a result tab by 0-based index", Grid, ARG_TAB, false, &[], true),
        cmd(I::GridSelectLastTab, "grid-select-last-tab", &[], "Select the last result tab", Grid, &[], false, &[("grid", "alt-9")], true),
        cmd(I::ConfirmYes, "confirm-yes", &[], "Accept the confirmation prompt", Always, &[], false, &[("confirm", "y"), ("confirm", "enter")], true),
        cmd(I::ConfirmNo, "confirm-no", &[], "Dismiss the confirmation prompt", Always, &[], false, &[("confirm", "n"), ("confirm", "escape")], true),
        cmd(I::RunChoiceSingle, "run-choice-single", &[], "Run only the statement at cursor", Always, &[], false, &[("run_choice", "1"), ("run_choice", "s")], true),
        cmd(I::RunChoiceSequence, "run-choice-sequence", &[], "Run the full statement sequence", Always, &[], false, &[("run_choice", "2"), ("run_choice", "a")], true),
        cmd(I::RunChoicePrev, "run-choice-prev", &[], "Highlight the previous run choice", Always, &[], false, &[("run_choice", "up")], true),
        cmd(I::RunChoiceNext, "run-choice-next", &[], "Highlight the next run choice", Always, &[], false, &[("run_choice", "down"), ("run_choice", "tab")], true),
        cmd(I::RunChoiceConfirm, "run-choice-confirm", &[], "Confirm the highlighted run choice", Always, &[], false, &[("run_choice", "enter")], true),
        cmd(I::RunChoiceCancel, "run-choice-cancel", &[], "Cancel the run-choice prompt", Always, &[], false, &[("run_choice", "escape")], true),
        cmd(I::PaneSearchOpen, "pane-search-open", &[], "Search within the active pane", Always, &[], false, &[("connections || tree || grid", "ctrl-f"), ("(connections || tree || grid) && vim_mode != off", "/")], true),
        cmd(I::PaneSearchNext, "pane-search-next", &[], "Jump to the next pane search match", Always, &[], false, &[("(connections || tree || grid) && vim_mode != off", "n")], true),
        cmd(I::PaneSearchPrev, "pane-search-prev", &[], "Jump to the previous pane search match", Always, &[], false, &[("(connections || tree || grid) && vim_mode != off", "N")], true),
        cmd(I::Scripts, "scripts", &[], "Browse and search saved scripts", Always, &[], false, &[], true),
        cmd(I::ReloadScripts, "reload-scripts", &[], "Reload saved script libraries from disk", Always, &[], false, &[], true),
        cmd(I::RunScript, "run-script", &[], "Run a saved script", Always, ARG_OPT_SCRIPT, false, &[], true),
        cmd(I::TrustLibrary, "trust-library", &[], "Review and trust a script library", Always, ARG_LIB_LABEL, false, &[], true),
        cmd(I::UntrustLibrary, "untrust-library", &[], "Remove trust for a script library", Always, ARG_LIB_TARGET, false, &[], true),
        cmd(I::History, "history", &[], "Browse query history", Always, &[], false, &[], true),
        cmd(I::ApproveScript, "approve-script", &[], "Approve the active saved script", Connected, &[], false, &[], false),
        cmd(I::RevokeApproval, "revoke-approval", &[], "Revoke approvals for the active saved script", Connected, &[], false, &[], false),
    ]
};

/// Returns the static specification for `id`.
#[must_use]
pub fn spec(id: CommandId) -> &'static CommandSpec {
    &REGISTRY[id as usize]
}

/// Looks up a command by exact canonical name or alias.
#[must_use]
pub fn lookup(name: &str) -> Option<&'static CommandSpec> {
    REGISTRY
        .iter()
        .find(|s| s.name == name || s.aliases.contains(&name))
}

/// Iterates over the commands available to `app`.
pub fn for_app(app: App) -> impl Iterator<Item = &'static CommandSpec> {
    REGISTRY
        .iter()
        .filter(move |s| matches!(app, App::Studio) || s.scout)
}

/// Validates `args` and translates a command invocation into a TEA [`Message`].
///
/// # Errors
///
/// Returns [`CommandError`] when `!` is disallowed, a required argument is missing,
/// an argument value is invalid, or unexpected extra arguments are passed.
pub fn to_message(id: CommandId, args: &Args) -> Result<Message, CommandError> {
    let s = spec(id);
    if args.bang && !s.bang {
        return Err(CommandError::NoBang(s.name));
    }
    if let Some(msg) = simple_message(id) {
        reject_extra(s.name, &args.values, 0)?;
        return Ok(msg);
    }
    let vals = args.values.as_slice();
    match id {
        CommandId::Set => return Ok(Message::Set(args.values.clone())),
        CommandId::Help => return Ok(Message::Help((!vals.is_empty()).then(|| vals.join(" ")))),
        CommandId::ExportCsv => {
            reject_extra(s.name, vals, 2)?;
            let fmt = require_arg(s.name, vals, 0, "format")?;
            if fmt != "csv" {
                return Err(invalid_arg(s.name, "format", fmt));
            }
            let path = require_arg(s.name, vals, 1, "path")?;
            return Ok(Message::ExportCsv {
                path: PathBuf::from(path),
                overwrite: args.bang,
            });
        }
        CommandId::SaveScript => {
            reject_extra(s.name, vals, 1)?;
            return Ok(Message::SaveScript(vals.first().cloned()));
        }
        CommandId::RunScript => {
            reject_extra(s.name, vals, 1)?;
            return Ok(Message::RunScript(vals.first().cloned()));
        }
        _ => {}
    }
    reject_extra(s.name, vals, 1)?;
    match id {
        CommandId::Connect => Ok(Message::Connect(
            require_arg(s.name, vals, 0, "connection")?.to_owned(),
        )),
        CommandId::Mode => {
            let raw = require_arg(s.name, vals, 0, "mode")?;
            AccessMode::from_str(raw)
                .map(Message::RequestMode)
                .map_err(|_| invalid_arg(s.name, "mode", raw))
        }
        CommandId::Focus => Ok(Message::Focus(parse_focus(
            s.name,
            require_arg(s.name, vals, 0, "pane")?,
        )?)),
        CommandId::SelectTab => Ok(Message::Tabs(EditorTabsMsg::Select(parse_arg(
            s.name, vals, "index",
        )?))),
        CommandId::GridSelectTab => Ok(Message::Grid(GridMsg::SelectTab(parse_arg(
            s.name, vals, "index",
        )?))),
        CommandId::OpenFile => Ok(Message::OpenFile(PathBuf::from(require_arg(
            s.name, vals, 0, "path",
        )?))),
        CommandId::ListMove => Ok(Message::Connections(ListMsg::Move(parse_arg(
            s.name, vals, "delta",
        )?))),
        CommandId::TreeMove => Ok(Message::Schema(TreeMsg::Move(parse_arg(
            s.name, vals, "delta",
        )?))),
        CommandId::GridMove => Ok(Message::Grid(GridMsg::Move(parse_grid_motion(
            s.name,
            require_arg(s.name, vals, 0, "direction")?,
        )?))),
        CommandId::TrustLibrary => Ok(Message::TrustLibrary(
            require_arg(s.name, vals, 0, "label")?.to_owned(),
        )),
        CommandId::UntrustLibrary => Ok(Message::UntrustLibrary(
            require_arg(s.name, vals, 0, "target")?.to_owned(),
        )),
        _ => Err(CommandError::Unavailable(format!(
            "`{}` has no message mapping",
            s.name
        ))),
    }
}

#[rustfmt::skip]
fn simple_message(id: CommandId) -> Option<Message> {
    use CommandId as I;
    use EditorTabsMsg as T;
    use GridMsg as G;
    use ListMsg as L;
    use Message as M;
    use TreeMsg as Tr;
    Some(match id {
        I::Palette => M::OpenPalette { prefill: String::new() },
        I::Disconnect => M::Disconnect, I::Run => M::Run, I::RunAtCursor => M::RunAtCursor,
        I::RunSelection => M::RunSelection, I::Cancel => M::Cancel, I::ReloadSchema => M::LoadSchema,
        I::ToggleVim => M::ToggleVim, I::Quit => M::Quit,
        I::NewTab => M::Tabs(T::New), I::CloseTab => M::Tabs(T::Close), I::ReopenTab => M::Tabs(T::ReopenClosed),
        I::NextTab => M::Tabs(T::Next), I::PrevTab => M::Tabs(T::Prev), I::SelectLastTab => M::Tabs(T::SelectLast),
        I::ListFirst => M::Connections(L::First), I::ListLast => M::Connections(L::Last),
        I::ListHalfPageDown => M::Connections(L::HalfPageDown), I::ListHalfPageUp => M::Connections(L::HalfPageUp),
        I::ListActivate => M::Connections(L::Activate),
        I::TreeFirst => M::Schema(Tr::First), I::TreeLast => M::Schema(Tr::Last),
        I::TreeHalfPageDown => M::Schema(Tr::HalfPageDown), I::TreeHalfPageUp => M::Schema(Tr::HalfPageUp),
        I::TreeExpand => M::Schema(Tr::Expand), I::TreeCollapse => M::Schema(Tr::Collapse), I::TreeToggle => M::Schema(Tr::Toggle),
        I::GridToggleVisual => M::Grid(G::ToggleVisual), I::GridYank => M::Grid(G::YankCell), I::GridYankRow => M::Grid(G::YankRow),
        I::GridNextTab => M::Grid(G::NextTab), I::GridPrevTab => M::Grid(G::PrevTab), I::GridSelectLastTab => M::Grid(G::SelectLastTab),
        I::ConfirmYes => M::ConfirmYes, I::ConfirmNo => M::ConfirmNo,
        I::RunChoiceSingle => M::ConfirmRunChoice(RunChoice::Single), I::RunChoiceSequence => M::ConfirmRunChoice(RunChoice::Sequence),
        I::RunChoicePrev => M::RunChoicePrev, I::RunChoiceNext => M::RunChoiceNext,
        I::RunChoiceConfirm => M::RunChoiceConfirm, I::RunChoiceCancel => M::RunChoiceCancel,
        I::PaneSearchOpen => M::PaneSearchOpen, I::PaneSearchNext => M::PaneSearchNext, I::PaneSearchPrev => M::PaneSearchPrev,
        I::Scripts => M::OpenScriptBrowser, I::ReloadScripts => M::ReloadScripts,
        I::History => M::OpenHistory,
        I::ApproveScript => M::ApproveScript, I::RevokeApproval => M::RevokeApproval,
        _ => return None,
    })
}

fn require_arg<'a>(
    command: &'static str,
    values: &'a [String],
    idx: usize,
    arg: &'static str,
) -> Result<&'a str, CommandError> {
    values
        .get(idx)
        .map(String::as_str)
        .ok_or(CommandError::MissingArg { command, arg })
}

fn reject_extra(command: &'static str, values: &[String], max: usize) -> Result<(), CommandError> {
    if let Some(extra) = values.get(max) {
        return Err(invalid_arg(command, "argument", extra));
    }
    Ok(())
}

fn invalid_arg(command: &'static str, arg: &'static str, value: &str) -> CommandError {
    CommandError::InvalidArg {
        command,
        arg,
        value: value.to_owned(),
    }
}

fn parse_arg<T: FromStr>(
    command: &'static str,
    values: &[String],
    arg: &'static str,
) -> Result<T, CommandError> {
    let raw = require_arg(command, values, 0, arg)?;
    raw.parse().map_err(|_| invalid_arg(command, arg, raw))
}

fn parse_focus(command: &'static str, raw: &str) -> Result<Focus, CommandError> {
    match raw {
        "connections" => Ok(Focus::Connections),
        "schema" => Ok(Focus::Schema),
        "editor" => Ok(Focus::Editor),
        "grid" => Ok(Focus::Grid),
        _ => Err(invalid_arg(command, "pane", raw)),
    }
}

fn parse_grid_motion(command: &'static str, raw: &str) -> Result<GridMotion, CommandError> {
    match raw {
        "up" => Ok(GridMotion::Up),
        "down" => Ok(GridMotion::Down),
        "left" => Ok(GridMotion::Left),
        "right" => Ok(GridMotion::Right),
        "page-up" => Ok(GridMotion::PageUp(GRID_PAGE_ROWS)),
        "page-down" => Ok(GridMotion::PageDown(GRID_PAGE_ROWS)),
        "half-page-up" => Ok(GridMotion::HalfPageUp),
        "half-page-down" => Ok(GridMotion::HalfPageDown),
        "first-row" => Ok(GridMotion::FirstRow),
        "last-row" => Ok(GridMotion::LastRow),
        "first-col" => Ok(GridMotion::FirstCol),
        "last-col" => Ok(GridMotion::LastCol),
        _ => Err(invalid_arg(command, "direction", raw)),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn sample(kind: ArgKind) -> String {
        match kind {
            ArgKind::Connection => "prod",
            ArgKind::Mode => "view",
            ArgKind::FocusTarget => "editor",
            ArgKind::ExportFormat => "csv",
            ArgKind::TabIndex | ArgKind::Delta => "1",
            ArgKind::Path => "/tmp/x",
            ArgKind::SetExpr => "vim_mode",
            ArgKind::Direction => "down",
            ArgKind::None | ArgKind::Rest => "x",
        }
        .into()
    }

    #[test]
    fn every_spec_maps_to_a_message() {
        assert!(!REGISTRY.is_empty(), "registry must not be empty");
        for s in REGISTRY {
            let values = s
                .args
                .iter()
                .filter(|a| !a.optional)
                .map(|a| sample(a.kind))
                .collect();
            let args = Args {
                bang: false,
                values,
            };
            assert!(to_message(s.id, &args).is_ok(), "{} has no message", s.name);
        }
    }

    #[test]
    fn spec_matches_registry_entries() {
        assert!(!REGISTRY.is_empty(), "registry must not be empty");
        for s in REGISTRY {
            assert!(std::ptr::eq(spec(s.id), s), "spec mismatch for {}", s.name);
        }
    }

    #[test]
    fn names_and_aliases_are_unique_kebab_case() {
        assert!(!REGISTRY.is_empty(), "registry must not be empty");
        let mut seen = HashSet::new();
        for s in REGISTRY {
            for n in std::iter::once(s.name).chain(s.aliases.iter().copied()) {
                assert!(seen.insert(n), "duplicate {n}");
                assert!(
                    !n.is_empty() && n.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                    "invalid command name `{n}`"
                );
            }
        }
    }

    fn a(vals: &[&str]) -> Args {
        Args {
            bang: false,
            values: vals.iter().map(|&s| s.into()).collect(),
        }
    }

    #[test]
    fn mode_args() {
        assert!(matches!(
            to_message(CommandId::Mode, &a(&["admin"])),
            Ok(Message::RequestMode(AccessMode::Admin))
        ));
        assert!(matches!(
            to_message(CommandId::Mode, &a(&["Edit"])),
            Ok(Message::RequestMode(AccessMode::Edit))
        ));
        assert!(matches!(
            to_message(CommandId::Mode, &a(&["root"])),
            Err(CommandError::InvalidArg { arg: "mode", .. })
        ));
        assert!(matches!(
            to_message(CommandId::Mode, &a(&[])),
            Err(CommandError::MissingArg { .. })
        ));
    }

    #[test]
    fn lookup_by_alias() {
        assert_eq!(lookup("q").map(|s| s.id), Some(CommandId::CloseTab));
        assert_eq!(lookup("qa").map(|s| s.id), Some(CommandId::Quit));
        assert_eq!(lookup("r").map(|s| s.id), Some(CommandId::Run));
        assert_eq!(lookup("w").map(|s| s.id), Some(CommandId::SaveScript));
        assert_eq!(lookup("e").map(|s| s.id), Some(CommandId::OpenFile));
        assert!(lookup("qui").is_none());
    }

    #[test]
    fn bang_only_where_allowed() {
        assert!(matches!(
            to_message(
                CommandId::Quit,
                &Args {
                    bang: true,
                    values: vec![],
                }
            ),
            Err(CommandError::NoBang("quit"))
        ));
        assert!(matches!(
            to_message(
                CommandId::ExportCsv,
                &Args {
                    bang: true,
                    values: vec!["csv".into(), "/tmp/out.csv".into()],
                }
            ),
            Ok(Message::ExportCsv {
                path,
                overwrite: true,
            }) if path == std::path::Path::new("/tmp/out.csv")
        ));
        assert!(matches!(
            to_message(
                CommandId::ExportCsv,
                &Args {
                    bang: false,
                    values: vec!["csv".into(), "/tmp/out.csv".into()],
                }
            ),
            Ok(Message::ExportCsv {
                path,
                overwrite: false,
            }) if path == std::path::Path::new("/tmp/out.csv")
        ));
    }

    #[test]
    fn scout_filter() {
        assert!(!REGISTRY.is_empty(), "registry must not be empty");
        assert!(for_app(App::Scout).all(|s| s.scout));
        assert!(for_app(App::Scout).all(|s| s.id != CommandId::Mode));
        assert_eq!(for_app(App::Studio).count(), REGISTRY.len());
    }

    #[test]
    #[rustfmt::skip]
    fn command_arg_mappings() {
        assert!(matches!(to_message(CommandId::Focus, &a(&["grid"])), Ok(Message::Focus(Focus::Grid))));
        assert!(matches!(to_message(CommandId::SelectTab, &a(&["0"])), Ok(Message::Tabs(EditorTabsMsg::Select(0)))));
        assert!(matches!(to_message(CommandId::GridSelectTab, &a(&["3"])), Ok(Message::Grid(GridMsg::SelectTab(3)))));
        assert!(matches!(to_message(CommandId::ListMove, &a(&["-1"])), Ok(Message::Connections(ListMsg::Move(-1)))));
        assert!(matches!(to_message(CommandId::TreeMove, &a(&["1"])), Ok(Message::Schema(TreeMsg::Move(1)))));
        assert!(matches!(to_message(CommandId::GridMove, &a(&["half-page-down"])), Ok(Message::Grid(GridMsg::Move(GridMotion::HalfPageDown)))));
        assert!(matches!(to_message(CommandId::RunChoiceSingle, &a(&[])), Ok(Message::ConfirmRunChoice(RunChoice::Single))));
        assert!(matches!(to_message(CommandId::SaveScript, &a(&[])), Ok(Message::SaveScript(None))));
        assert!(matches!(to_message(CommandId::SaveScript, &a(&["a.sql"])), Ok(Message::SaveScript(Some(p))) if p == "a.sql"));
        assert!(matches!(to_message(CommandId::Help, &a(&["export", "csv"])), Ok(Message::Help(Some(t))) if t == "export csv"));
        assert!(matches!(to_message(CommandId::Set, &a(&["vim_mode!"])), Ok(Message::Set(v)) if v == vec!["vim_mode!"]));
        assert!(matches!(to_message(CommandId::Set, &a(&[])), Ok(Message::Set(v)) if v.is_empty()));
    }

    #[test]
    fn command_validation_errors() {
        assert!(matches!(
            to_message(CommandId::ExportCsv, &a(&["json", "/tmp/a"])),
            Err(CommandError::InvalidArg { arg: "format", .. })
        ));
        assert!(matches!(
            to_message(CommandId::Quit, &a(&["extra"])),
            Err(CommandError::InvalidArg {
                arg: "argument",
                ..
            })
        ));
    }

    #[test]
    fn every_provisional_keymap_command_is_registered() {
        let provisional = concat!(
            "run run-at-cursor run-selection cancel focus mode disconnect quit ",
            "new-tab close-tab reopen-tab next-tab prev-tab select-tab select-last-tab ",
            "list-move list-first list-last list-half-page-down list-half-page-up list-activate ",
            "tree-move tree-first tree-last tree-half-page-down tree-half-page-up ",
            "tree-expand tree-collapse tree-toggle reload-schema ",
            "grid-move grid-toggle-visual grid-yank grid-yank-row ",
            "grid-next-tab grid-prev-tab grid-select-tab grid-select-last-tab ",
            "confirm-yes confirm-no ",
            "run-choice-single run-choice-sequence run-choice-prev ",
            "run-choice-next run-choice-confirm run-choice-cancel ",
            "pane-search-open pane-search-next pane-search-prev",
        );
        for name in provisional.split_whitespace() {
            assert!(lookup(name).is_some(), "missing command `{name}`");
        }
    }
}
