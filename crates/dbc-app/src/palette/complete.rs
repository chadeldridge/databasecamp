//! Tab completion for palette command-line names and arguments.

use datagear::AccessMode;

use crate::command::{self, ArgKind};
use crate::state::{Conn, State};

/// Result of attempting to complete the current palette command line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Completion {
    /// Immediate completion candidates computed purely from [`State`].
    Candidates(Vec<String>),
    /// Path completion requires filesystem access via [`Effect::CompletePath`](crate::Effect::CompletePath).
    NeedsPath {
        /// Path prefix typed by the user.
        prefix: String,
    },
}

/// Computes completions for `line` (without a leading `:`) against `state`.
#[must_use]
pub fn complete(line: &str, state: &State) -> Completion {
    let trimmed = line.trim_start();
    let Some((cmd_token, rest)) = trimmed.split_once(char::is_whitespace) else {
        let names = command::for_app(state.app)
            .filter(|s| s.name.starts_with(trimmed))
            .map(|s| s.name.to_owned())
            .collect();
        return Completion::Candidates(names);
    };
    let cmd_name = cmd_token.strip_suffix('!').unwrap_or(cmd_token);
    let Some(spec) =
        command::for_app(state.app).find(|s| s.name == cmd_name || s.aliases.contains(&cmd_name))
    else {
        return Completion::Candidates(Vec::new());
    };
    let (arg_idx, prefix) = active_arg(rest);
    let Some(arg_spec) = spec.args.get(arg_idx) else {
        return Completion::Candidates(Vec::new());
    };
    complete_arg(arg_spec.kind, prefix, state)
}

/// Returns the longest shared UTF-8 prefix across all `items`.
#[must_use]
pub(crate) fn longest_common_prefix(items: &[String]) -> String {
    let Some((first, rest)) = items.split_first() else {
        return String::new();
    };
    let mut len = first.len();
    for item in rest {
        let common = first
            .chars()
            .zip(item.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>();
        len = len.min(common);
    }
    first[..len].to_owned()
}

/// Returns the last whitespace-delimited token in `input` (without leading `:`).
#[must_use]
pub(crate) fn current_token(input: &str) -> &str {
    let line = input.strip_prefix(':').unwrap_or(input);
    let start = last_token_start(line);
    &line[start..]
}

/// Replaces the final whitespace-delimited token in `input` with `replacement`.
#[must_use]
pub(crate) fn replace_last_token(input: &str, replacement: &str) -> String {
    let (colon, line) = input
        .strip_prefix(':')
        .map_or(("", input), |rest| (":", rest));
    let start = last_token_start(line);
    format!("{colon}{}{replacement}", &line[..start])
}

fn last_token_start(line: &str) -> usize {
    line.rfind(char::is_whitespace).map_or(0, |idx| {
        idx + line[idx..].chars().next().map_or(0, char::len_utf8)
    })
}

fn active_arg(rest: &str) -> (usize, &str) {
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    let ends_with_ws = rest.ends_with(char::is_whitespace);
    if ends_with_ws {
        (tokens.len(), "")
    } else {
        let prefix = tokens.last().copied().unwrap_or("");
        (tokens.len().saturating_sub(1), prefix)
    }
}

fn complete_arg(kind: ArgKind, prefix: &str, state: &State) -> Completion {
    match kind {
        ArgKind::Connection => Completion::Candidates(
            state
                .connections
                .profiles
                .iter()
                .filter(|p| p.name.starts_with(prefix))
                .map(|p| p.name.clone())
                .collect(),
        ),
        ArgKind::Mode => Completion::Candidates(filter_static(mode_candidates(state), prefix)),
        ArgKind::FocusTarget => Completion::Candidates(filter_static(
            ["connections", "schema", "editor", "grid"],
            prefix,
        )),
        ArgKind::ExportFormat => Completion::Candidates(filter_static(["csv"], prefix)),
        ArgKind::Path => Completion::NeedsPath {
            prefix: prefix.to_owned(),
        },
        ArgKind::SetExpr => Completion::Candidates(filter_static(
            crate::settings::SETTING_NAMES.iter().copied(),
            prefix,
        )),
        ArgKind::None | ArgKind::TabIndex | ArgKind::Rest | ArgKind::Delta | ArgKind::Direction => {
            Completion::Candidates(Vec::new())
        }
    }
}

fn filter_static(items: impl IntoIterator<Item = &'static str>, prefix: &str) -> Vec<String> {
    items
        .into_iter()
        .filter(|item| item.starts_with(prefix))
        .map(str::to_owned)
        .collect()
}

fn mode_candidates(state: &State) -> Vec<&'static str> {
    let ceiling = match &state.conn {
        Conn::Connected(info) => Some(info.max_mode),
        Conn::Disconnected | Conn::Connecting { .. } => None,
    };
    AccessMode::ALL
        .into_iter()
        .filter(|m| ceiling.is_none_or(|c| m.within(c)))
        .map(mode_name)
        .collect()
}

const fn mode_name(mode: AccessMode) -> &'static str {
    match mode {
        AccessMode::View => "view",
        AccessMode::Edit => "edit",
        AccessMode::Manage => "manage",
        AccessMode::Admin => "admin",
    }
}
