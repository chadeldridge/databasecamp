//! Command-line argument definition for the `datascout` binary.

use std::path::PathBuf;

/// Command-line options for the `datascout` read-only terminal client.
#[derive(clap::Parser, Debug)]
#[command(
    name = "datascout",
    version,
    about = "DataScout: read-only database client. Runs only reads, plus scripts approved for View whose effect the classifier cannot determine.",
    long_about = None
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
