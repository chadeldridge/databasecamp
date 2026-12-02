# DataBaseCamp

A secure, open-source database studio for the terminal, with native Linux and macOS GUIs planned.

| Component | Crate | Description |
|---|---|---|
| DataBaseCamp | `apps/dbc` | Full studio (TUI first, GUI later) |
| DataScout | `apps/datascout` | Lightweight read-only CLI/TUI |
| DataPack | `crates/datapack` | Core engine |
| DataGear | `crates/datagear` | Extension API for drivers, dialects and cloud providers |

Initial targets: PostgreSQL, MySQL, MongoDB and BigQuery, with first-class Google Cloud SQL support.

## Building

```sh
cargo build
cargo run -p dbc
cargo run -p dbc-scout
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for how to build, test and submit changes.

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option. See the `LICENSE-APACHE` and `LICENSE-MIT` files for the full text.
