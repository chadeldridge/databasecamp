//! DataScout: read-only database CLI/TUI.

mod cli;

use clap::Parser;
use datapack::guard::App;
use dbc_tui::AppConfig;

use crate::cli::Cli;

fn main() -> color_eyre::Result<()> {
    let cli = Cli::parse();
    dbc_tui::launch(
        AppConfig {
            app: App::Scout,
            profiles_path: cli.profiles,
            settings_path: cli.settings,
            keymap_path: cli.keymap,
            initial_connection: cli.connection,
        },
        "datascout",
        env!("CARGO_PKG_VERSION"),
    )
}
