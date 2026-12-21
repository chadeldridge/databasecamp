# Settings (`settings.toml`)

`settings.toml` controls editor mode, result limits, and Vim options. By default it lives in the platform config directory returned by `datapack::paths::project_dirs()`:

- Linux: `$XDG_CONFIG_HOME/dbc/settings.toml` (typically `~/.config/dbc/settings.toml`)
- macOS: `~/Library/Application Support/dbc/settings.toml`

Override the path on startup with `dbc --settings <PATH>`.

## Example

```toml
vim_mode = true
idle_revert_minutes = 15
max_rows = 10000

[vim]
use_system_clipboard = "on_yank"
relative_line_numbers = true
smartcase_search = true
```

## Reference

Unknown keys are rejected (`deny_unknown_fields`). All keys are optional and fall back to their defaults.

| Key | `:set` name | Type / values | Default | Range | Description |
|---|---|---|---|---|---|
| `vim_mode` | `vim_mode` | `bool` | `true` | — | Enable modal Vim editing in the SQL editor and pane navigation |
| `idle_revert_minutes` | `idle_revert_minutes` | `u32` | `15` | `1..=1440` | Minutes of inactivity before raised access modes revert |
| `max_rows` | `max_rows` | `usize` | `10000` | `1..=1000000` | Maximum rows retained per statement result |
| `vim.use_system_clipboard` | `use_system_clipboard` | `"always"`, `"never"`, `"on_yank"` | `"on_yank"` | — | System clipboard sync policy for Vim registers |
| `vim.relative_line_numbers` | `relative_line_numbers` | `bool` | `true` | — | Show relative line numbers in the editor gutter |
| `vim.smartcase_search` | `smartcase_search` | `bool` | `true` | — | Ignore search case unless the pattern contains an uppercase letter |

### Clipboard Policy Values

- `"always"` — sync every yank and delete to the system clipboard; unnamed put reads the system clipboard.
- `"never"` — touch the system clipboard only when the `"+` register is named explicitly.
- `"on_yank"` — sync yanks (not deletes) to the system clipboard; unnamed put reads the unnamed register.

## Persistence and Errors

- **Comments are not preserved on write.** Running `:set` or `toggle-vim` rewrites `settings.toml` from the serialized `Settings` struct (atomically via a temporary file and rename, mode `0600` on Unix). Any comments or custom formatting in the file are removed on the first write.
- **Invalid files fall back to defaults.** If `settings.toml` contains malformed TOML, unknown keys, or out-of-range values, the app still starts with default settings and displays a persistent status-line error reporting `file:line:col` and the reason.
- **Immediate effect.** `:set` updates the running session immediately (including idle-revert timeout, `max_rows` for subsequent runs, Vim mode, and Vim options). See [palette.md](palette.md#set-options) for `:set` syntax.
