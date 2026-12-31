# Saved Scripts, Approvals, Query History, and DataScout

> Approvals and access modes are application safeguards, not database permissions. Anyone who can edit these files can change them; use database logins and grants for real access control.

Saved scripts let you keep reusable `.sql` files with typed `{{VAR}}` parameters, organize personal and shared libraries, and approve exact script bodies to run in lower access modes without escalating the whole session. Every query and script execution is optionally recorded in a local query history, and **DataScout** (`datascout`) runs the same engine under a View-only lock.

## Script Libraries

DataBaseCamp discovers saved scripts from a personal library and any shared libraries listed in `settings.toml`.

### Personal and Shared Directories

- **Personal library:** `<data_dir>/scripts/`, where `<data_dir>` is the platform data directory returned by `ProjectDirs::from("", "", "dbc").data_dir()`:
  - Linux: `$XDG_DATA_HOME/dbc/scripts/` (typically `~/.local/share/dbc/scripts/`)
  - macOS: `~/Library/Application Support/dbc/scripts/`
  - A missing personal directory loads cleanly as an empty library on first launch.
  - Personal approvals live in `<data_dir>/scripts/approvals.toml` and require no trust step.
- **Shared libraries:** configured in `settings.toml` under `[scripts]`:

  ```toml
  [scripts]
  libraries = [
      "~/team-sql",
      "../shared-scripts",
      "/opt/company/sql",
  ]
  ```

  - A leading `~` expands to the user's home directory.
  - Relative paths resolve against the directory containing `settings.toml`.
  - Each shared library keeps its own `approvals.toml` at its root, which is ignored until explicitly trusted (see [Trusting Shared Libraries](#trusting-shared-libraries)).

### Scanning Rules and Script IDs

- A library folder holds `*.sql` files up to **8 levels deep**, plus an optional `approvals.toml` at its root.
- **Hidden entries** (names starting with `.`) and **symlinks** are skipped.
- A script's ID is `<label>/<relative path without .sql>` using `/` separators (for example, `personal/monthly` or `team/reports/find-person`).
- The label is `personal` for the personal library, and the folder's file name for each shared library.
- If two libraries share the same label, later libraries receive numeric suffixes: `-2`, `-3`, and so on (for example, `sql`, `sql-2`, `sql-3`).
- An unreadable, non-UTF-8, or malformed `.sql` file is listed in the browser with its error message (never its contents) without preventing the rest of the library from loading.

### Browsing and Saving Scripts

- `:scripts` opens the fuzzy-searchable script browser showing each script's ID, name, trust badge (`personal`, `trusted`, `untrusted`, or `changed`), approval count for the active connection, and any load error. Pressing `Enter` opens the script in a new editor tab.
- `:reload-scripts` rescans all libraries from disk.
- `:save-script [<label>/<relative-path>]` (alias `:w`) saves the active editor tab atomically. Existing file permissions are preserved on Unix; new files use mode `0644`. A `.sql` extension is added when omitted. Paths that are absolute, contain `..`, or do not end in `.sql` are rejected. Saving on a scratch tab requires a target name (for example, `:w personal/report.sql`).

## Script Header Format

Scripts are plain `.sql` files with an optional TOML header inside a leading `--` comment block:

```sql
-- dbc:script
-- name = "Find person"
-- description = "Look up a person by name"
-- dialect = "postgres"
-- [vars.NAME]
-- type = "text"
-- [vars.SINCE]
-- type = "date"
-- default = "2020-01-01"
SELECT first, last FROM people WHERE name = {{NAME}} AND created >= {{SINCE}};
```

- The first line must be `-- dbc:script`. Each subsequent leading `--` line belongs to the header with a leading `-- ` (or bare `--`) stripped, and is parsed as TOML. The body begins at the first line that does not start with `--` and is kept byte for byte.
- A file without `-- dbc:script` is a plain saved script with no declared variables.
- Variable names match `[A-Za-z_][A-Za-z0-9_]*`. Every `{{NAME}}` used in the body must be declared in the header, and every declared variable must be used in the body.
- Supported types: `text`, `integer`, `number`, `boolean`, `date`, `timestamp`, `uuid`. Optional fields per variable:
  - `nullable = true` — allows empty/null input.
  - `default = "..."` — value used when the variable field is left untouched in the variable form.
  - `secret = true` — masks input as `•`, holds the value in `SecretString`, excludes it from logs and `Debug` output, and redacts it in query history.

## Variables as Bound Parameters

Variable values are **always sent as bound parameters**, never interpolated into SQL text. Variable values cannot alter the SQL that was classified or approved.

- Write placeholders without quotes:

  ```sql
  SELECT first, last FROM people WHERE name = {{NAME}};
  ```

  Do **not** write `= '{{NAME}}'`. Placing `{{NAME}}` inside a string literal fails with an error explaining how to fix it.
- For pattern matching, concatenate the wildcards with the parameter instead of quoting the placeholder:

  ```sql
  SELECT first, last FROM people WHERE name LIKE '%' || {{NAME}};
  ```

- `{{` inside a string literal or SQL comment is treated as literal text, not a variable.
- Identifiers (table names, column names, `ORDER BY` targets) cannot be parameterized.
- A dialect-aware scanner replaces each `{{NAME}}` with the driver's native placeholder (`$1`, `$2`, ... for PostgreSQL; `?` for MySQL). That parameterized SQL is what gets classified, fingerprinted, and executed.

### Running Scripts and the Variable Form

- `:run-script [<id>]` runs a saved script (or the active script tab when `<id>` is omitted). If the active tab has unsaved edits, the saved version on disk runs and the status line reports `running saved version`.
- Scripts with no variables execute immediately. Scripts with variables open the variable form:
  - `Tab` / `Down` and `Shift+Tab` / `Up` move between fields.
  - `Enter` on the last field, or `Ctrl+Enter` from any field, validates inputs and runs.
  - `Esc` cancels without running.
  - Leaving a field with a `default` untouched applies the default.
  - `secret = true` fields render every grapheme as `•`.
  - Validation errors focus the first failing field and show the reason beneath it.

## Approvals (`approvals.toml`)

An approval lets a specific script body run in chosen lower access modes (for example, `view`) on chosen connections or environment tags, without escalating the interactive session.

Approvals live in `approvals.toml` at the root of each library:

```toml
[[approval]]
script = "reports/find-person.sql"        # informational; matching is by fingerprint
fingerprint = "sha256:…"
modes = ["view"]                          # modes this approval unlocks
connections = ["reporting-prod"]          # profile names, and/or:
environments = ["prod"]                   # profile environment tags
approved_by = "Chad Eldridge"             # self-declared text
approved_at = 2026-12-03T10:00:00Z
note = "Monthly report; reviewed with DBA"
# signature = "…"                         # reserved for signed approvals
```

### How Matching and Fingerprinting Work

- **Fingerprint:** a SHA-256 over the parameterized SQL (normalized only for LF line endings and trailing whitespace), the canonical variable declarations, and the dialect ID. Any other edit changes the fingerprint so the approval no longer matches.
- **Scope:** an approval must list the current access mode in `modes` and match the active profile by name (`connections`) or environment tag (`environments`). Comparisons are case-sensitive. An approval with neither `connections` nor `environments` never applies.
- **Stale edit indicator:** while editing a script tab, DataBaseCamp re-parses and re-fingerprints the buffer 150 ms after the last edit. If the file had matching approvals and the edited buffer no longer matches any of them, the tab title displays `— approval no longer applies`.
- **Re-read at run time:** executing a script re-reads both the `.sql` file and the library's `approvals.toml` and re-checks trust, so edits made after opening the browser take effect immediately.

### Granting and Revoking Approvals

- `:approve-script` (requires an active, clean, saved script tab and an active connection) opens the approval review overlay displaying:
  - the full parameterized SQL,
  - each statement's index and classification,
  - all variable declarations,
  - the granted modes, connections, and environments (defaulting to the current mode, profile name, and profile environment), and
  - the safeguard notice verbatim.
- `approved_by` defaults to `git config user.name` (falling back to `$USER`) and is editable.
- Nothing is written until you focus **Confirm**, type `y`, and press `Enter`. Granting an approval does not depend on the session's current mode, because `approvals.toml` itself is a user-editable file.
- Writing an approval to a shared library changes its `approvals.toml`, flipping the library's trust state to `Changed` until you run `:trust-library <label>` again.
- `:revoke-approval` removes every approval entry matching the active saved script's current fingerprint and reports how many entries were removed.

### Execution Under an Approval

1. If the session's current access mode already permits every statement, the script runs normally without consulting approvals.
2. Otherwise, DataBaseCamp looks for a matching approval from the personal library or a trusted shared library.
3. **Ceiling check:** every statement with a known kind (`DataWrite`, `SchemaChange`, `Destructive`) must remain within the connection's `max_mode`. Approvals cannot raise a connection past its ceiling. (`Unknown` statements are exempt because approvals exist to permit reviewed unclassifiable scripts.)
4. **Short-lived session:** the approved script runs on a temporary session using the credentials for the mode the script needs (capped at `max_mode`), applying `db_guard` only if that effective mode is `View`. Your interactive session and mode stay untouched.
5. **Status badge:** while results from an approved run are displayed, the status bar shows:
   - `APPROVED` when all statements were classified and verified, or
   - `APPROVED · UNVERIFIED` when any statement was classified as `Unknown`.

## Trusting Shared Libraries

Approvals inside a shared library's `approvals.toml` are ignored until you review and trust that file.

- Trust records are stored in `<data_dir>/trust.toml` (mode `0600`), mapping each library's canonical directory path to the SHA-256 and snapshot of its `approvals.toml` when you last trusted it.
- The personal library needs no trust step.
- `:trust-library <label>` opens the trust-review diff overlay:
  - For an **untrusted** library, the diff is shown against an empty file.
  - For a **changed** library (modified since you last trusted it), the diff compares the previously trusted snapshot to the current `approvals.toml`.
  - Confirming (`y` or `Enter`) trusts the exact text shown. Before saving, the runtime re-reads `approvals.toml`; if it changed while you were reviewing, trust is refused and you must review again.
- `:untrust-library <label|path>` removes the trust entry by label or raw stored path.
- **Moved or renamed libraries:** trust is keyed by canonical path. Moving or renaming a library causes it to appear untrusted (failing closed) until you review and trust it again. Stale entries are never removed automatically; pass the old path to `:untrust-library <path>` to remove a deleted or moved entry.
- Both `:trust-library` and `:untrust-library` are available in DataScout because trusting only loads approvals; DataScout still enforces its own read-only rule.

## The DataScout Rule

**DataScout** (`datascout`) is a lightweight read-only client built on the same engine:

```sh
datascout [--profiles <PATH>] [--settings <PATH>] [--keymap <PATH>] [<CONNECTION>]
```

It intentionally has no `--mode` flag.

### Allowed and Blocked Statements

- **Allowed:** `Read` and `TransactionControl` statements, plus `Unknown` statements **only** when covered by a trusted approval for `view` on that connection.
- **Always refused (even when approved):** anything classified as `DataWrite`, `SchemaChange`, or `Destructive`. Attempting to run an approved write fails with `RunDenied::ScoutWrite` (for example, `DataScout is read-only: statement 0 (DataWrite) writes`) and executes nothing.
- Approved `Unknown` scripts run in `View` mode and display the `APPROVED · UNVERIFIED` badge, because the classifier could not prove the script cannot write.

### Three-Layer View Lock

DataScout locks access to `View` in three independent runtime layers (rather than relying on a separate Cargo feature):

1. `Session::open` initializes `ModeState::locked(AccessMode::View)` for `App::Scout`.
2. `guard::plan_run` treats `App::Scout` as `View` and refuses known writes (`DataWrite`, `SchemaChange`, `Destructive`) even when an approval matches.
3. `dbc-app` filters out every `scout: false` command via `command::for_app(App::Scout)` (`mode`, `save-script`, `approve-script`, and `revoke-approval`). Forbidden bindings in a shared `keymap.toml` resolve to unbound instead of failing to load, and any `Message::RequestMode` is refused with `DataScout is locked to VIEW`.

## Query History

Every ad-hoc query run, script run, and guard denial is recorded locally unless opted out per connection.

- **Location:** `<data_dir>/history.jsonl` (mode `0600` on Unix), appended one JSON object per line (`O_APPEND`).
- **Rotation:** when the file reaches or would exceed **10 MiB**, it is renamed to `history.1.jsonl` (replacing any previous backup) and a new `history.jsonl` is started.
- **Per-connection opt-out:** set `history = false` on a profile in `connections.toml` (defaults to `true`). When disabled, nothing is written for that connection, not even the SQL text.

  ```toml
  [[connection]]
  name = "sensitive-prod"
  driver = "postgres"
  host = "db.internal"
  database = "payroll"
  user = "payroll_ro"
  history = false
  ```

- **Secret variable redaction:** variables declared with `secret = true` are recorded with `"value": null, "secret": true`. Raw secret values are never written to `history.jsonl`.
- **Recorded fields:** UTC timestamp (`at`), `connection`, `login_mode`, `sql`, optional `script`, `fingerprint`, `approved_by`, `verified`, `vars`, `outcome` (`ok` with `rows`, `error` with `message`, or `denied` with `reason`), and `elapsed_ms`.
- **Write errors:** failures to write history appear as a status notice and never fail the query run itself.
- **Browsing:** `:history` opens the history overlay showing up to the last **1 000** entries, newest first, with local time, connection, login mode, `APPROVED` / `APPROVED · UNVERIFIED` tag, outcome, and first line of SQL. Type to fuzzy-filter (`/` works naturally as a filter prefix). Pressing `Enter` opens the entry's SQL in a new scratch editor tab; it never re-runs the query automatically.

## Safeguard Notice

Run `:help modes` inside DataBaseCamp or DataScout to display this notice at any time:

> Approvals and access modes are application safeguards, not database permissions. Anyone who can edit these files can change them; use database logins and grants for real access control.

For real access control, use separate database logins and server-side grants. See also [SECURITY.md](../SECURITY.md).
