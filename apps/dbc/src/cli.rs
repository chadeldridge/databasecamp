//! Command-line argument definition for the `dbc` binary.

use std::path::PathBuf;

/// Command-line options for the `dbc` terminal database studio.
#[derive(clap::Parser, Debug)]
#[command(
    name = "dbc",
    version,
    about = "DataBaseCamp database studio",
    long_about = None,
    after_help = dbc_app::MODE_DISCLAIMER
)]
pub struct Cli {
    /// Path to the connection profiles file (`connections.toml`).
    #[arg(
        long,
        value_name = "PATH",
        help = "Path to the connection profiles file (connections.toml)",
        long_help = None
    )]
    pub profiles: Option<PathBuf>,

    /// Path to the settings file (`settings.toml`).
    #[arg(
        long,
        value_name = "PATH",
        help = "Path to the settings file (settings.toml)",
        long_help = None
    )]
    pub settings: Option<PathBuf>,

    /// Path to the keymap file (`keymap.toml`).
    #[arg(
        long,
        value_name = "PATH",
        help = "Path to the keymap file (keymap.toml)",
        long_help = None
    )]
    pub keymap: Option<PathBuf>,

    /// Connection profile name to open on startup.
    #[arg(
        value_name = "CONNECTION",
        help = "Connection profile name to open on startup",
        long_help = None
    )]
    pub connection: Option<String>,
}
