# DataBaseCamp

A secure, open-source database studio for the terminal, with native Linux and macOS GUIs planned.

| Component | Crate | Description |
|---|---|---|
| DataBaseCamp | `apps/dbc` | Full studio (TUI first, GUI later) |
| DataScout | `apps/datascout` | Lightweight read-only CLI/TUI |
| DataPack | `crates/datapack` | Core engine |
| DataGear | `crates/datagear` | Extension API for drivers, dialects and cloud providers |

**Status:** Phase 2a (database gears and sessions) is complete. DataGear defines the driver, connection, cancellation, TLS, and schema-tree traits, with `gear-postgres` (PostgreSQL) and `gear-mysql` (MySQL) implemented. DataPack provides the mode guard, connection profiles, credential storage, saved-scripts engine, SSH tunnels, and live `Session` management (mode-aware logins, `db_guard`, idle revert, and short-lived approved runs). The TUI, CLI, and GUI (`apps/dbc`, `apps/datascout`) follow next.

Access modes (View, Edit, Manage, Admin), approvals, and `db_guard` are a best-effort application safeguard, not a database permission. See [SECURITY.md](SECURITY.md).

Supported databases: PostgreSQL and MySQL are ready; MongoDB, BigQuery, and Google Cloud SQL are planned for later phases.

## Connections and Sessions

Connection profiles live in `connections.toml` and reference secrets in the OS keychain or encrypted vault rather than storing literal passwords:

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
