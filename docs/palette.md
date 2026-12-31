# Command Palette and Ex Commands

Press `Ctrl+Shift+P` (or `Ctrl+P` in any mode/terminal) to open the command palette.

- **Fuzzy search** (no leading `:`): matches command names and descriptions using smart-case fuzzy scoring.
- **Command line** (leading `:`): runs app commands by exact name or alias, or Vim-style ex commands on the active editor buffer. Typing `:` as the first character switches the palette to command-line mode.
- In Vim mode, `:` in Normal mode opens the palette prefilled with `:`; in Visual mode it prefills `:'<,'>`.
- Press `Tab` to complete command names and arguments (`connection`, `mode`, `pane`, `format`, `:set` options, and filesystem paths).
- Every command routes through `update`, so access-mode checks and escalation confirmation apply identically to key bindings.
- Commands unavailable in the origin context (such as `disconnect` when disconnected) appear dimmed and report their reason if invoked.

Note: access modes, approvals, and `db_guard` are application safeguards, not database permissions.

## Registered Commands

Global chords (`ctrl-shift-p`, `ctrl-p`, `f5`, `ctrl-enter`, `f6`, `f8`, `alt-d`, `ctrl-t`, `ctrl-w`, `ctrl-shift-t`, `ctrl-q`, `ctrl-s`, `ctrl-o`) apply when no modal overlay (`palette`, `confirm`, `run_choice`) is open.

| Command | Aliases | Context | Args / `!` | Default bindings | Description |
|---|---|---|---|---|---|
| `palette` | — | Always | — | `ctrl-shift-p`, `ctrl-p` | Open the command palette |
| `connect` | — | Always | `<connection>` | — | Connect to a saved profile |
| `disconnect` | — | Connected | — | `alt-d` | Disconnect from the active database |
| `run` | `r` | Always | — | `f5` | Run the active editor buffer |
| `run-at-cursor` | — | Always | — | `ctrl-enter` | Run the selection or statement at cursor |
| `run-selection` | — | Always | — | `f6` | Run the selected SQL text |
| `cancel` | — | Always | — | `f8` | Cancel the running query |
| `reload-schema` | — | Connected | — | `tree`: `ctrl-r`, `r` | Reload the database schema tree |
| `mode` | — | Always | `<mode>` (`scout: false`) | — | Switch session access mode (`view`, `edit`, `manage`, `admin`) |
| `toggle-vim` | — | Always | — | — | Toggle modal Vim editing |
| `focus` | — | Always | `<pane>` | — | Focus a workspace pane (`connections`, `schema`, `editor`, `grid`) |
| `export` | — | Connected | `csv <path>`, `!` | — | Export the active result as CSV |
| `new-tab` | — | Always | — | `ctrl-t` | Open a new scratch editor tab |
| `close-tab` | `q` | Always | — | `ctrl-w` | Close the active editor tab |
| `reopen-tab` | — | Always | — | `ctrl-shift-t` | Reopen the most recently closed tab |
| `next-tab` | — | Editor | — | `editor`: `ctrl-tab`, `ctrl-pagedown` | Switch to the next editor tab |
| `prev-tab` | — | Editor | — | `editor`: `ctrl-shift-tab`, `ctrl-pageup` | Switch to the previous editor tab |
| `select-tab` | — | Editor | `<index>` (0-based) | — | Select an editor tab by 0-based index |
| `select-last-tab` | — | Editor | — | `editor`: `alt-9` | Select the last editor tab |
| `quit` | `qa` | Always | — | `ctrl-q` | Quit the application |
| `save-script` | `w` | Always | `[path]` (`scout: false`) | `ctrl-s` | Save the active editor script to a library |
| `open` | `e` | Always | `<path>` | `ctrl-o` | Open a SQL file in a new tab |
| `set` | — | Always | `[expr]` | — | View or change application settings |
| `help` | — | Always | `[topic]` | — | Show help for commands and options (`patterns`, `export`, `modes`) |
| `list-move` | — | Connections | `<delta>` | — | Move selection in the connections list |
| `list-first` | — | Connections | — | `connections && vim_mode != off`: `g g` | Select the first connection profile |
| `list-last` | — | Connections | — | `connections && vim_mode != off`: `G` | Select the last connection profile |
| `list-half-page-down` | — | Connections | — | `connections && vim_mode != off`: `ctrl-d` | Scroll connections list down half a page |
| `list-half-page-up` | — | Connections | — | `connections && vim_mode != off`: `ctrl-u` | Scroll connections list up half a page |
| `list-activate` | — | Connections | — | `connections`: `enter` | Connect to the selected profile |
| `tree-move` | — | Tree | `<delta>` | — | Move selection in the schema tree |
| `tree-first` | — | Tree | — | `tree && vim_mode != off`: `g g` | Select the first schema tree row |
| `tree-last` | — | Tree | — | `tree && vim_mode != off`: `G` | Select the last schema tree row |
| `tree-half-page-down` | — | Tree | — | `tree && vim_mode != off`: `ctrl-d` | Scroll schema tree down half a page |
| `tree-half-page-up` | — | Tree | — | `tree && vim_mode != off`: `ctrl-u` | Scroll schema tree up half a page |
| `tree-expand` | — | Tree | — | `tree`: `right`, `enter` | Expand the selected schema node |
| `tree-collapse` | — | Tree | — | `tree`: `left` | Collapse the selected schema node |
| `tree-toggle` | — | Tree | — | — | Toggle the selected schema node |
| `grid-move` | — | Grid | `<direction>` | — | Move the active cell in the result grid |
| `grid-toggle-visual` | — | Grid | — | `grid && vim_mode != off`: `v` | Toggle visual selection in the result grid |
| `grid-yank` | — | Grid | — | `grid && vim_mode != off`: `y` | Yank the active grid cell or selection |
| `grid-yank-row` | — | Grid | — | `grid && vim_mode != off`: `y y` | Yank the active grid row as TSV |
| `grid-next-tab` | — | Grid | — | `grid`: `ctrl-tab`, `ctrl-pagedown` | Switch to the next result tab |
| `grid-prev-tab` | — | Grid | — | `grid`: `ctrl-shift-tab`, `ctrl-pageup` | Switch to the previous result tab |
| `grid-select-tab` | — | Grid | `<index>` (0-based) | — | Select a result tab by 0-based index |
| `grid-select-last-tab` | — | Grid | — | `grid`: `alt-9` | Select the last result tab |
| `confirm-yes` | — | Always | — | `confirm`: `y`, `enter` | Accept the confirmation prompt |
| `confirm-no` | — | Always | — | `confirm`: `n`, `escape` | Dismiss the confirmation prompt |
| `run-choice-single` | — | Always | — | `run_choice`: `1`, `s` | Run only the statement at cursor |
| `run-choice-sequence` | — | Always | — | `run_choice`: `2`, `a` | Run the full statement sequence |
| `run-choice-prev` | — | Always | — | `run_choice`: `up` | Highlight the previous run choice |
| `run-choice-next` | — | Always | — | `run_choice`: `down`, `tab` | Highlight the next run choice |
| `run-choice-confirm` | — | Always | — | `run_choice`: `enter` | Confirm the highlighted run choice |
| `run-choice-cancel` | — | Always | — | `run_choice`: `escape` | Cancel the run-choice prompt |
| `pane-search-open` | — | Always | — | `connections \|\| tree \|\| grid`: `ctrl-f`; with `vim_mode != off`: `/` | Search within the active pane |
| `pane-search-next` | — | Always | — | `(connections \|\| tree \|\| grid) && vim_mode != off`: `n` | Jump to the next pane search match |
| `pane-search-prev` | — | Always | — | `(connections \|\| tree \|\| grid) && vim_mode != off`: `N` | Jump to the previous pane search match |
| `scripts` | — | Always | — | — | Browse and search saved scripts |
| `reload-scripts` | — | Always | — | — | Reload saved script libraries from disk |
| `run-script` | — | Always | `[script]` | — | Run a saved script |
| `trust-library` | — | Always | `<label>` | — | Review and trust a script library |
| `untrust-library` | — | Always | `<target>` | — | Remove trust for a script library by label or path |
| `history` | — | Always | — | — | Browse query history |
| `approve-script` | — | Connected | — (`scout: false`) | — | Review and approve the active saved script |
| `revoke-approval` | — | Connected | — (`scout: false`) | — | Revoke approvals for the active saved script |

`grid-move` accepts: `up`, `down`, `left`, `right`, `page-up`, `page-down`, `half-page-up`, `half-page-down`, `first-row`, `last-row`, `first-col`, `last-col`.

Lookup is exact by name or alias (no prefix abbreviation). Arguments are whitespace-separated; double quotes support escapes (`\"`, `\\`, `\n`, `\t`), single quotes are literal, and `!` immediately after a command name sets bang mode (allowed only on `export`).

## Ex Commands

Ex commands operate on logical lines of the active editor buffer (excluding a trailing empty slice after a final `\n`), each as a single undo step. App commands reject leading ranges.

### Ranges

Addresses: 1-based line numbers (`0` is valid only as a `:m`/`:t` destination), `.` (cursor line), `$` (last logical line), `'<` / `'>` (last visual selection bounds), and `+N`/`-N` offsets (for example `.,+1`, `$-2`). Separators are `,` or `;`; `%` selects the whole buffer.

Reversed ranges (such as `:5,3d`) swap silently with a status notice. Missing visual marks or lines past the end report an error without mutating the buffer.

### Line and Edit Commands

| Command | Default range | Notes |
|---|---|---|
| `:<addr>` | — | Jump to the resolved line (for example `:5`, `:$`) |
| `:[range]d [reg]` (`delete`) | Current line | Delete lines; fills unnamed or named linewise register (registers require Vim mode) |
| `:[range]y [reg]` (`yank`) | Current line | Yank lines into unnamed or named linewise register |
| `:[range]m <dest>` (`move`) | Current line | Move lines after `<dest>` (`:m 0` moves to top) |
| `:[range]t <dest>` (`co`, `copy`) | Current line | Copy lines after `<dest>` (`:t .` duplicates) |
| `:[range]sort[!] [inu]` (`sor`) | Whole buffer | Sort lines; `!` reverses, `i` ignores case, `n` sorts numerically, `u` deduplicates |
| `:noh` (`nohlsearch`) | None | Clear active Vim search highlighting |
| `:[range]s/pat/repl/[flags]` (`substitute`) | Current line | Substitute using any non-alphanumeric delimiter; empty pattern reuses last search |
| `:[range]g/pat/<cmd>` (`global`) | Whole buffer | Mark matching lines first, then run `<cmd>` (`d`, `m`, `t`, `s`, `normal`, `y`) |
| `:[range]v/pat/<cmd>` (`vglobal`) | Whole buffer | Inverted `:global` (runs on non-matching lines) |
| `:[range]normal <keys>` (`norm`) | Current line | Replay Vim key notation per line from column 0 in Normal mode (ends with `<Esc>`); requires Vim mode |

`:s` with flag `c` opens the confirmation overlay accepting `y` (replace), `n` (skip), `a` (replace all remaining), `l` (replace this and stop), or `q`/`Esc` (stop), grouped into one undo step.

`:normal` accepts literal characters and `<Esc>`, `<CR>`, `<Tab>`, `<BS>`, `<lt>`, `<Space>`, arrow/nav/function keys, and modifiers `<C-x>`, `<M-x>`/`<A-x>`, `<S-x>`, `<D-x>`.

### Pattern Subset (`:s`, `:g`, `:v`)

Patterns are literal text, not regular expressions:

- `^` at the start anchors to line start; `$` at the end anchors to line end.
- `\` escapes the next character (for example `\/`, `\\`, `\^`, `\$`).
- In replacements, `&` expands to the matched text and `\&` writes a literal `&`. Multi-line `\n` replacement is not supported.
- Flags for `:s`: `g` (all matches in a line), `c` (confirm each), `i` (force case-insensitive), `I` (force case-sensitive). Otherwise `smartcase_search` decides.
- Unescaped regex metacharacters (`.`, `*`, `+`, `?`, `(`, `)`, `[`, `]`, `{`, `}`, `|`, mid-pattern `^`/`$`) match literally and show `"patterns are literal (see :help-patterns)"` on the status line.

## `:set` Options

Pass one or more expressions left-to-right (applied atomically):

- `name` — turn a boolean option on
- `noname` — turn a boolean option off
- `name!` — toggle a boolean option
- `name?` — display the current value
- `name=value` — assign a value

Option names: `vim_mode`, `use_system_clipboard`, `relative_line_numbers`, `smartcase_search`, `idle_revert_minutes`, `max_rows`. Changes take effect immediately and persist to `settings.toml` (see [settings.md](settings.md)).

## CSV Export (`:export csv <path>`)

Exports the result currently displayed in the grid to RFC 4180 CSV with `\n` line endings and a column-name header row:

- Fields containing `,`, `"`, `\r`, `\n`, or leading/trailing whitespace are double-quoted; internal `"` are doubled.
- `NULL` and untyped `Other` values without text render as empty unquoted fields.
- Empty strings render as `""`.
- Binary (`Bytes`) values render as `\x` followed by lowercase hex.
- **No formula-injection prefixing** is performed: values are exported verbatim for data fidelity. Review untrusted data before opening exported files in spreadsheet software.
- Existing files are never overwritten unless `:export!` is used. On Unix, exported files are created with mode `0600`.
