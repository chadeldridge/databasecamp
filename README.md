# DataBaseCamp

A secure, open-source database studio for the terminal, with native Linux and macOS GUIs planned.

| Component | Crate | Description |
|---|---|---|
| DataBaseCamp | `apps/dbc` | Full studio (TUI first, GUI later) |
| DataScout | `apps/datascout` | Lightweight read-only CLI/TUI |
| DataPack | `crates/datapack` | Core engine |
| DataGear | `crates/datagear` | Extension API for drivers, dialects and cloud providers |

**Status:** Phase 1 (foundation) is complete, with its follow-ups: repo tooling and CI, plus the security core. DataGear provides access modes, a SQL statement classifier and script variable templates. DataPack provides the mode guard, connection profiles, credential storage and the saved-scripts engine (script files, approvals, library trust and approved-run planning). The saved-scripts UI and execution arrive in Phase 2, along with the database drivers and user interface.

Access modes (View, Edit, Manage, Admin) are a best-effort application safeguard, not a database permission. See [SECURITY.md](SECURITY.md).

Initial targets: PostgreSQL, MySQL, MongoDB and BigQuery, with first-class Google Cloud SQL support.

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
