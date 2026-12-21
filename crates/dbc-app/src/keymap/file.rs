//! Loading user key bindings from `keymap.toml`.

use std::path::PathBuf;

use serde::Deserialize;

use crate::command::{self, Args, CommandError, CommandId};
use crate::keymap::{Binding, BindingAction, ContextExpr, KeymapError, parse_context, parse_keys};
use crate::palette::cmdline::{self, Dispatch};

const NOT_APP_COMMAND: &str = "keymap commands must be app commands";

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawKeymap {
    bind: Vec<toml::Spanned<RawBind>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBind {
    context: Option<toml::Spanned<String>>,
    keys: toml::Spanned<String>,
    command: Option<toml::Spanned<String>>,
    unbind: Option<toml::Spanned<bool>>,
}

/// Returns the default path to `keymap.toml` in the user's configuration directory.
#[must_use]
pub fn default_keymap_path() -> Option<PathBuf> {
    Some(
        datapack::paths::project_dirs()?
            .config_dir()
            .join("keymap.toml"),
    )
}

/// Parses a `keymap.toml` file into user [`Binding`] entries.
///
/// Errors report the supplied `file` name with 1-based line and column numbers.
/// Commands are validated against the full command registry so shared keymap files
/// remain valid across applications.
///
/// # Errors
///
/// Returns [`KeymapError::At`] on malformed TOML, unknown fields, invalid context
/// expressions, invalid key sequences, ex commands/ranges, or invalid `command`/`unbind`
/// combinations.
pub fn parse_keymap(src: &str, file: &str) -> Result<Vec<Binding>, KeymapError> {
    let raw: RawKeymap = toml::from_str(src).map_err(|err| {
        let (line, col) = line_col(src, err.span().map_or(0, |s| s.start));
        KeymapError::at(file, line, col, err.message())
    })?;
    raw.bind
        .into_iter()
        .map(|entry| parse_bind(entry, src, file))
        .collect()
}

fn parse_bind(
    entry: toml::Spanned<RawBind>,
    src: &str,
    file: &str,
) -> Result<Binding, KeymapError> {
    let bind_start = entry.span().start;
    let bind = entry.into_inner();
    let context = match bind.context {
        Some(ctx) => {
            let span_start = ctx.span().start;
            parse_context(ctx.get_ref()).map_err(|err| remap_error(err, src, file, span_start))?
        }
        None => ContextExpr::Ident("true".to_owned()),
    };
    let keys_start = bind.keys.span().start;
    let keys =
        parse_keys(bind.keys.get_ref()).map_err(|err| remap_error(err, src, file, keys_start))?;
    let action = match (bind.command, bind.unbind) {
        (Some(cmd), None) => {
            let cmd_start = cmd.span().start;
            let (id, args) = parse_keymap_command(cmd.get_ref()).map_err(|msg| {
                let (line, col) = line_col(src, cmd_start);
                KeymapError::at(file, line, col, msg)
            })?;
            BindingAction::Command(id, args)
        }
        (None, Some(unbind)) if *unbind.get_ref() => BindingAction::Unbind,
        (Some(_), Some(_)) => {
            let (line, col) = line_col(src, bind_start);
            return Err(KeymapError::at(
                file,
                line,
                col,
                "specify exactly one of `command` or `unbind`",
            ));
        }
        (None, None | Some(_)) => {
            let (line, col) = line_col(src, bind_start);
            return Err(KeymapError::at(
                file,
                line,
                col,
                "specify either `command` or `unbind = true`",
            ));
        }
    };
    Ok(Binding {
        context,
        keys,
        action,
    })
}

fn parse_keymap_command(src: &str) -> Result<(CommandId, Args), String> {
    let parsed = cmdline::parse_line(src).map_err(|e| e.to_string())?;
    if parsed.range.is_some() {
        return Err(NOT_APP_COMMAND.to_owned());
    }
    match cmdline::dispatch(&parsed) {
        Ok(Dispatch::App(_)) => {
            let spec = command::lookup(&parsed.name)
                .ok_or_else(|| CommandError::Unknown(parsed.name.clone()).to_string())?;
            Ok((
                spec.id,
                Args {
                    bang: parsed.bang,
                    values: parsed.args,
                },
            ))
        }
        Ok(Dispatch::Ex(_)) => Err(NOT_APP_COMMAND.to_owned()),
        Err(err) => Err(err.to_string()),
    }
}

fn remap_error(err: KeymapError, src: &str, file: &str, span_start: usize) -> KeymapError {
    let (line, base_col) = line_col(src, span_start);
    let KeymapError::At { col, msg, .. } = err;
    KeymapError::at(file, line, base_col + col.saturating_sub(1), msg)
}

fn line_col(src: &str, offset: usize) -> (usize, usize) {
    let mut end = offset.min(src.len());
    while end > 0 && !src.is_char_boundary(end) {
        end -= 1;
    }
    let prefix = &src[..end];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let col = prefix
        .rfind('\n')
        .map_or(prefix, |nl| &prefix[nl + 1..])
        .chars()
        .count()
        + 1;
    (line, col)
}
