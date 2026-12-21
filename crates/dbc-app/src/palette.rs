//! Command palette state, fuzzy command ranking, and overlay interaction.

pub mod cmdline;
pub mod fuzzy;

use nucleo::pattern::{CaseMatching, Normalization, Pattern};
use nucleo::{Config, Matcher};

use crate::command::{self, CommandContext, CommandId, CommandSpec};
use crate::keymap::Context;
use crate::state::State;

/// Active input mode of the command palette overlay.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PaletteForm {
    /// Fuzzy search over registered command names and descriptions.
    Fuzzy,
    /// `:` command-line input mode.
    CommandLine,
}

/// A single command entry displayed in the fuzzy palette list.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PaletteItem {
    /// Canonical identifier of the command.
    pub id: CommandId,
    /// Kebab-case command name.
    pub name: &'static str,
    /// Short human-readable command description.
    pub description: &'static str,
    /// Whether the command is available in the palette's origin context.
    pub available: bool,
    /// Sorted unique Unicode scalar indices matched inside `"{name} {description}"`.
    pub match_indices: Vec<u32>,
}

/// State for the modal command palette overlay.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PaletteState {
    /// Current input text.
    pub input: String,
    /// Cursor position as a Unicode scalar index into `input`.
    pub cursor: usize,
    /// Active form (`Fuzzy` or `CommandLine`).
    pub form: PaletteForm,
    /// Ranked command items shown in fuzzy form.
    pub items: Vec<PaletteItem>,
    /// Index of the highlighted item in `items`.
    pub selected: usize,
    /// Context that was active when the palette was opened.
    pub origin: Context,
    /// Inline error displayed in the palette, if any.
    pub error: Option<String>,
    /// Active completion candidates.
    pub completions: Vec<String>,
}

impl PaletteState {
    /// Opens the palette pre-filled with `prefill` from `origin`.
    #[must_use]
    pub fn open(prefill: &str, origin: Context, state: &State) -> Self {
        let is_cmdline = prefill.starts_with(':');
        let form = if is_cmdline {
            PaletteForm::CommandLine
        } else {
            PaletteForm::Fuzzy
        };
        let items = if is_cmdline {
            Vec::new()
        } else {
            rank_commands(prefill, &origin, state)
        };
        Self {
            input: prefill.to_owned(),
            cursor: prefill.chars().count(),
            form,
            items,
            selected: 0,
            origin,
            error: None,
            completions: Vec::new(),
        }
    }

    /// Switches the palette into command-line form with `input` and cursor at the end.
    pub(crate) fn switch_to_command_line(&mut self, input: String) {
        self.cursor = input.chars().count();
        self.input = input;
        self.form = PaletteForm::CommandLine;
        self.items.clear();
        self.selected = 0;
        self.error = None;
        self.completions.clear();
    }

    /// Inserts `ch` at `self.cursor` and advances the cursor.
    pub(crate) fn insert_char(&mut self, ch: char) {
        let byte = char_to_byte(&self.input, self.cursor);
        self.input.insert(byte, ch);
        self.cursor += 1;
        self.error = None;
    }

    /// Deletes the character before `self.cursor`, returning `true` when modified.
    pub(crate) fn backspace(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        let start = char_to_byte(&self.input, self.cursor - 1);
        let end = char_to_byte(&self.input, self.cursor);
        self.input.replace_range(start..end, "");
        self.cursor -= 1;
        self.error = None;
        true
    }
}

/// Ranks commands visible to `state.app` against `query` for the given `origin` context.
///
/// An empty query preserves registry order. Unavailable commands stay listed
/// after available ones.
#[must_use]
pub fn rank_commands(query: &str, origin: &Context, state: &State) -> Vec<PaletteItem> {
    if query.is_empty() {
        let mut items: Vec<PaletteItem> = command::for_app(state.app)
            .map(|spec| to_item(spec, *origin, Vec::new()))
            .collect();
        items.sort_by_key(|item| !item.available);
        return items;
    }
    let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
    let mut matcher = Matcher::new(Config::DEFAULT);
    let mut buf = Vec::new();
    let mut scored: Vec<(usize, u32, PaletteItem)> = command::for_app(state.app)
        .enumerate()
        .filter_map(|(idx, spec)| {
            let haystack = format!("{} {}", spec.name, spec.description);
            let (score, indices) =
                fuzzy::score_with_indices(&pattern, &mut matcher, &mut buf, &haystack)?;
            Some((idx, score, to_item(spec, *origin, indices)))
        })
        .collect();
    scored.sort_by(|a, b| {
        b.2.available
            .cmp(&a.2.available)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.0.cmp(&b.0))
    });
    scored.into_iter().map(|(_, _, item)| item).collect()
}

const fn is_available(context: CommandContext, origin: Context) -> bool {
    match context {
        CommandContext::Connected => origin.connected,
        CommandContext::Always
        | CommandContext::Editor
        | CommandContext::Grid
        | CommandContext::Tree
        | CommandContext::Connections => true,
    }
}

const fn to_item(spec: &'static CommandSpec, origin: Context, indices: Vec<u32>) -> PaletteItem {
    PaletteItem {
        id: spec.id,
        name: spec.name,
        description: spec.description,
        available: is_available(spec.context, origin),
        match_indices: indices,
    }
}

fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map_or(s.len(), |(byte, _)| byte)
}
