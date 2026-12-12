//! Connection profiles: TOML files describing how to reach a database.
//!
//! Profiles never contain secrets. A credential is a reference (`keyring`,
//! `gcp-iam`, ...) that is resolved at connect time, and any secret-looking
//! field in the file is rejected at load time.

mod load;
mod profile;

pub use datagear::TlsMode;
pub(crate) use load::locate_error;
pub use load::{default_profiles_path, load_profiles, parse_profiles};
pub use profile::{
    ConfigError, ConnectionProfile, CredentialRef, ProfilesFile, SshAuth, SshConfig,
};
