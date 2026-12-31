# DataBaseCamp

A secure, open-source database studio for the terminal, with native Linux and macOS GUIs planned.

| Component | Crate | Description |
|---|---|---|
| DataBaseCamp | `apps/dbc` | Full studio (TUI first, GUI later) |
| DataScout | `apps/datascout` | Lightweight read-only CLI/TUI |
| DataPack | `crates/datapack` | Core engine |
| DataGear | `crates/datagear` | Extension API for drivers, dialects and cloud providers |

**Status:** Phase 2 is complete through saved scripts, query history, and DataScout. DataGear defines the driver, connection, cancellation, TLS, and schema-tree traits, with `gear-postgres` (PostgreSQL) and `gear-mysql` (MySQL) implemented. DataPack provides the mode guard, connection profiles, credential storage, saved-script libraries and approvals, append-only query history, SSH tunnels, and live `Session` management (mode-aware logins, `db_guard`, idle revert, and short-lived approved runs). `dbc-app`, `dbc-tui`, `apps/dbc`, and View-locked `apps/datascout` deliver the interactive terminal studio and read-only client (connection list, schema tree, multi-tab SQL editor with Vim mode, command palette, saved-scripts UI, query history overlay, result grid, cancel, and access-mode escalation with idle revert). Native GUIs follow next.

Access modes (View, Edit, Manage, Admin), approvals, and `db_guard` are a best-effort application safeguard, not a database permission. See [SECURITY.md](SECURITY.md).

Supported databases: PostgreSQL and MySQL are ready; MongoDB, BigQuery, and Google Cloud SQL are planned for later phases.

## Connections and Sessions

Connection profiles live in `connections.toml` — loaded by default from `~/.config/dbc/connections.toml` on Linux (`$XDG_CONFIG_HOME/dbc/connections.toml`) and `~/Library/Application Support/dbc/connections.toml` on macOS (via `datapack::config::default_profiles_path()`), or from `--profiles <PATH>` — and reference secrets in the OS keychain or encrypted vault rather than storing literal passwords:

```toml
[[connection]]
name = "prod-postgres"
driver = "postgres"
host = "db.internal"
port = 5432
database = "app"
user = "app_ro"
credential = { kind = "keyring", key = "prod-pg-ro" }
tls = "verify-full"
max_mode = "edit"
db_guard = true

[connection.mode_credentials.edit]
kind = "vault"
key = "prod-pg-rw"

[connection.ssh]
host = "bastion.internal"
user = "alice"
auth = { kind = "agent" }
```

### TLS Modes

| `tls` | Behavior |
|---|---|
| `verify-full` | Verify certificate chain and server hostname (default). |
| `verify-ca` | Verify certificate chain against trusted roots; skip hostname check. |
| `insecure-skip-verify` | Encrypt the connection without verifying the server certificate. |
| `disabled` | Plaintext connection (use only on trusted local sockets or inside an encrypted SSH tunnel). |

- **PostgreSQL (`gear-postgres`)** verifies against the OS trust store via `rustls-platform-verifier` and supports TLS even over Unix sockets (using `tls_server_name` for SNI).
- **MySQL (`gear-mysql`)** verifies against `webpki-roots` (built into `mysql_async` rustls TLS) and **refuses** non-`disabled` TLS over Unix sockets or SSH tunnels; set `tls = "disabled"` explicitly to rely on SSH tunnel encryption (never silently downgraded).

## Usage

Launch the terminal database studio with `dbc`:

```sh
dbc [--profiles <PATH>] [--settings <PATH>] [--keymap <PATH>] [CONNECTION]
```

- `--profiles <PATH>` — override the path to `connections.toml`.
- `--settings <PATH>` — override the path to `settings.toml`.
- `--keymap <PATH>` — override the path to `keymap.toml`.
- `[CONNECTION]` — connect to the named profile automatically on startup.

For the read-only client (View-locked with no `--mode` flag; see [docs/scripts.md](docs/scripts.md#the-datascout-rule)):

```sh
datascout [--profiles <PATH>] [--settings <PATH>] [--keymap <PATH>] [CONNECTION]
```

Documentation for the palette, saved scripts, configuration, and key bindings:

- [docs/palette.md](docs/palette.md) — command palette, registered commands, ex commands, pattern subset, `:set` options, and CSV export.
- [docs/scripts.md](docs/scripts.md) — saved script libraries, `{{VAR}}` parameters, `approvals.toml`, library trust, query history, and DataScout.
- [docs/settings.md](docs/settings.md) — `settings.toml` reference, defaults, ranges, and persistence behavior.
- [docs/keymap.md](docs/keymap.md) — `keymap.toml` format, context expressions, key syntax, examples, and terminal caveats.

Logs are written only to `dbc.log` in the platform state/data directory (`~/.local/state/dbc/dbc.log` on Linux, `~/Library/Application Support/dbc/dbc.log` on macOS) and never to the terminal; set `DBC_LOG` to adjust the filter (default `info`). Access modes are an application safeguard, not a database permission.

### Default Key Bindings

| Context | Key | Action |
|---|---|---|
| Global | `Ctrl+Shift+P` / `Ctrl+P` | Open the command palette |
|---|---|---|
| Global | `F5` | Run whole editor buffer |
| Global | `Ctrl+Enter` | Run selection or statement at cursor (prompts when multiple statements exist) |
| Global | `F6` | Run highlighted selection |
| Global | `F8` | Cancel running query |
| Global | `F1` / `F2` / `F3` / `F4` | Focus Connections / Schema / Editor / Grid pane |
| Global | `Alt+v` / `Alt+e` / `Alt+m` / `Alt+a` | Request `VIEW` / `EDIT` / `MANAGE` / `ADMIN` access mode |
| Global | `Alt+d` | Disconnect active session |
| Global | `Ctrl+t` / `Ctrl+w` / `Ctrl+Shift+t` | New / close / reopen closed editor tab |
| Global | `Ctrl+q` | Quit (`Ctrl+c` copies inside the editor) |
| Connections | `Up` / `Down`, `Enter` | Select profile, connect |
| Schema | `Up` / `Down`, `Right` / `Enter`, `Left`, `Ctrl+r` / `r` | Navigate, expand, collapse, reload schema |
| Editor | `Ctrl+Tab` / `Ctrl+PageDown`, `Ctrl+Shift+Tab` / `Ctrl+PageUp`, `Alt+1`..`Alt+8`, `Alt+9` | Next, previous, indexed, or last editor tab |
| Editor (Vim, default) | `NORMAL`, `INSERT`, `VISUAL`, `V-LINE`, `V-BLOCK`, `REPLACE`, `O-PENDING` | Modal editing (see [Vim Mode](#vim-mode)) |
| Editor (non-modal) | Arrows, `Ctrl+Left` / `Ctrl+Right`, `Home` / `End`, `Ctrl+Home` / `Ctrl+End`, `PageUp` / `PageDown`, `Shift`+motion | Move cursor or extend selection |
| Editor (non-modal) | `Tab`, `Backspace`, `Delete`, `Ctrl+a`, `Ctrl+c` / `Ctrl+x` / `Ctrl+v`, `Ctrl+z`, `Ctrl+y` / `Ctrl+Shift+z` | Indent (4 spaces), delete, select all, copy/cut/paste, undo, redo |
| Grid | Arrows, `PageUp` / `PageDown`, `Home` / `End` | Move cell cursor, page rows, jump to first/last column |
| Grid | `Ctrl+Tab` / `Ctrl+PageDown`, `Ctrl+Shift+Tab` / `Ctrl+PageUp`, `Alt+1`..`Alt+8`, `Alt+9` | Next, previous, indexed, or last result tab |
| Confirm overlay | `y` / `Enter`, `n` / `Esc` | Confirm or cancel mode escalation |
| Run-choice overlay | `1` / `s`, `2` / `a`, `Up` / `Down` / `Tab` + `Enter`, `Esc` | Run single statement, run full sequence, or cancel |

### Vim Mode

Vim modal editing is enabled by default in the SQL editor (`NORMAL`, `INSERT`, `VISUAL`, `V-LINE`, `V-BLOCK`, `REPLACE`, and `O-PENDING` modes) and for navigation in non-editor panes. Global chords (`F1`–`F8`, `Ctrl+Enter`, `Alt+v`/`e`/`m`/`a`/`d`, `Ctrl+t`/`w`/`q`, etc.) pass through in every mode.

- **Editor (Tier 1 scope):** counts and motions (`h`/`j`/`k`/`l`, `w`/`b`/`e`/`ge`, `W`/`B`/`E`, `0`/`^`/`$`, `gg`/`G`, `f`/`F`/`t`/`T`/`;`/`,`, `%`, `{`/`}`), text objects (`iw`/`aw`, quotes, brackets/parens/braces), operators (`d`, `c`, `y`, `>`, `<`, `gu`/`gU`/`~`, `r`, `J`, `p`/`P`), named/numbered/black-hole/clipboard registers (`"`), dot repeat (`.`), visual modes (`v`, `V`, `Ctrl+v`), undo/redo (`u`, `Ctrl+r`), and in-buffer search (`/`/`?`, `n`/`N`, `*`/`#`, `Ctrl+f`).
- **Non-editor panes:** Connections, Schema, and Grid support Vim-style `j`/`k`, `gg`/`G`, `Ctrl+d`/`Ctrl+u`, `/` and `Ctrl+f` search with `n`/`N`; Grid also supports `h`/`l`/`w`/`b`/`0`/`$`, `v` block selection, and `y`/`yy` yank.
- **Disabling Vim mode:** set `vim_mode = false` in [`settings.toml`](docs/settings.md) or run `:set novim_mode` / `toggle-vim` to use the non-modal editor bindings above.

## Building

```sh
cargo build
cargo run -p databasecamp
cargo run -p dbc-scout
```

## Development

```sh
cargo xtask setup   # once after cloning: install pinned tools and git hooks
cargo xtask check   # run every gate CI runs
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for how to build, test and submit changes.

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option. See the `LICENSE-APACHE` and `LICENSE-MIT` files for the full text.
