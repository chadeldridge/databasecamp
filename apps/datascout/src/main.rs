//! DataScout: read-only database CLI/TUI.

mod cli;

use clap::Parser;
use datapack::guard::App;
use dbc_tui::AppConfig;

use crate::cli::Cli;

fn main() -> color_eyre::Result<()> {
    let cli = Cli::parse();
    color_eyre::install()?;

    let log_dir =
        dbc_tui::logging::default_log_dir().unwrap_or_else(|| std::env::temp_dir().join("dbc"));
    let _log_guard = dbc_tui::init_logging(&log_dir)?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting datascout");

    dbc_tui::run(AppConfig {
        app: App::Scout,
        profiles_path: cli.profiles,
        settings_path: cli.settings,
        keymap_path: cli.keymap,
        initial_connection: cli.connection,
    })
}
