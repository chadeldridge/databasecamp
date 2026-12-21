# Key Bindings (`keymap.toml`)

`keymap.toml` defines user key bindings and unbinds that layer on top of the command registry defaults. By default it lives in:

- Linux: `$XDG_CONFIG_HOME/dbc/keymap.toml` (typically `~/.config/dbc/keymap.toml`)
- macOS: `~/Library/Application Support/dbc/keymap.toml`

Override the path on startup with `dbc --keymap <PATH>`.

## File Format

Each entry is a `[[bind]]` table with:

- `keys` (required): whitespace-separated sequence of key chords.
- `context` (optional, default `"true"`): boolean expression controlling when the binding applies.
- Exactly one of:
  - `command`: an app command line without a leading `:` (name or alias plus arguments). Ex commands and ranges are rejected.
  - `unbind = true`: removes matching default bindings in that context.

Unknown fields are rejected (`deny_unknown_fields`). If any entry is invalid, the entire `keymap.toml` is ignored, defaults are loaded, and a persistent status-line error reports `file:line:col` and the reason.

User bindings take precedence over defaults; among user bindings, later entries win. Unbinding a prefix of a multi-key sequence leaves the longer sequence intact.

Commands are validated against the full registry so a single `keymap.toml` remains valid across both DataBaseCamp and DataScout.

## Context Expressions

Grammar (highest precedence first): `!` (negation), `(...)` (grouping), `&&` (and), `||` (or). Comparisons use `==` or `!=`.

Identifiers:

- `true` — always matches
- `editor`, `grid`, `tree`, `connections` — focused pane when no overlay is open
- `palette`, `confirm`, `run_choice`, `info` — active modal overlay
- `substitute_confirm` — active `:s/.../c` overlay (recognized by the context evaluator; not yet accepted by the parser)
- `connected` — active database session is connected

Mode comparison: `vim_mode == <mode>` or `vim_mode != <mode>`, where `<mode>` is one of `normal`, `insert`, `visual`, `replace`, `operator`, or `off`.

## Key Syntax

Sequences split on whitespace (for example `"g g"`, `"space r"`). Each chord joins optional modifiers with `-` followed by a key name:

- **Modifiers:** `ctrl`, `alt`, `shift`, `super` (case-insensitive, no duplicates).
- **Named keys:** `space`, `up`, `down`, `left`, `right`, `enter`, `escape`/`esc`, `tab`, `backtab`, `backspace`, `delete`/`del`, `home`, `end`, `pageup`/`pgup`, `pagedown`/`pgdn`, `insert`/`ins`, `f1`–`f24`.
- **Characters:** any single Unicode scalar value (including `-` for hyphen, or `ctrl--` for `Ctrl+-`). Uppercase ASCII characters imply `shift` when no other modifier is present.

## Examples

```toml
# Run the buffer with Space+r in editor Normal mode.
[[bind]]
context = "editor && vim_mode == normal"
keys = "space r"
command = "run"

# Bind a shortcut to switch focus to the grid pane.
[[bind]]
context = "editor"
keys = "ctrl-g"
command = "focus grid"

# Request ADMIN mode (still opens the confirmation overlay).
[[bind]]
context = "connected"
keys = "ctrl-alt-a"
command = "mode admin"

# Disable Ctrl+r reload in the schema tree.
[[bind]]
context = "tree"
keys = "ctrl-r"
unbind = true
```

## Terminal Caveat: `Ctrl+Shift+P` vs `Ctrl+P`

On startup, `dbc-tui` enables the kitty keyboard enhancement protocol (`DISAMBIGUATE_ESCAPE_CODES | REPORT_ALTERNATE_KEYS`) when the terminal reports support. Terminals without it (such as older `tmux` configurations without `extended-keys` or some SSH setups) cannot distinguish `Ctrl+Shift+P` from `Ctrl+P`.

Both `ctrl-shift-p` and `ctrl-p` are bound to `palette` in every mode. When keyboard enhancement is unavailable, the status line displays a one-time hint:

`Ctrl+Shift+P unavailable in this terminal; use Ctrl+P`
