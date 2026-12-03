//! Library trust: which shared `approvals.toml` files the user has reviewed.
//!
//! A library's approvals are ignored until the user trusts it, pinned to the
//! file's exact contents. Any change makes it [`TrustState::Changed`] and its
//! approvals stay ignored until it is trusted again. Personal libraries need
//! no trust. Like approvals themselves this is an application safeguard, not
//! protection against a local user who can edit the trust file.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use super::fingerprint::sha256_text;
use super::{ApprovalsFile, ScriptError, parse_approvals};
use crate::config::locate_error;

/// Whether a library's approvals may be used.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TrustState {
    /// The user's own library; no trust step is needed.
    Personal,
    /// The approvals file matches what the user trusted.
    Trusted,
    /// The library was never trusted (or its directory is unreadable).
    Untrusted,
    /// The approvals file differs from what was trusted.
    Changed {
        /// The approvals text at the last trust, for showing a diff.
        previous: String,
    },
}

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct TrustFile {
    #[serde(default, rename = "library")]
    libraries: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: PathBuf,
    sha256: String,
    snapshot: String,
}

/// The user's record of trusted shared libraries.
///
/// Entries are keyed by canonical library directory (which must be valid
/// UTF-8). The store is persisted to a TOML file on every change. With
/// concurrent writers the last writer wins; lost entries fail closed (the
/// library needs trusting again).
#[derive(Debug)]
pub struct TrustStore {
    path: PathBuf,
    personal_dir: Option<PathBuf>,
    entries: BTreeMap<PathBuf, (String, String)>,
}

impl TrustStore {
    /// Opens the store at `path`; a missing file is an empty store.
    ///
    /// `personal_dir` is the user's personal script library (canonicalised
    /// when [`state`](Self::state) runs, so it may be created later);
    /// `state` reports it as [`TrustState::Personal`].
    ///
    /// # Errors
    ///
    /// [`ScriptError::Io`] if the file cannot be read, or
    /// [`ScriptError::Trust`] if it is not a valid trust file. Callers
    /// should then treat every library as untrusted.
    pub fn open(path: &Path, personal_dir: Option<&Path>) -> Result<Self, ScriptError> {
        let entries = match std::fs::read_to_string(path) {
            Ok(src) => {
                let file: TrustFile = toml::from_str(&src).map_err(|e| {
                    let (line, message) = locate_error(&src, &e);
                    ScriptError::Trust { line, message }
                })?;
                file.libraries
                    .into_iter()
                    .map(|e| (e.path, (e.sha256, e.snapshot)))
                    .collect()
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path: path.to_owned(),
            personal_dir: personal_dir.map(Path::to_owned),
            entries,
        })
    }

    /// The default trust file, `trust.toml` in the app data directory.
    #[must_use]
    pub fn default_path() -> Option<PathBuf> {
        Some(
            ProjectDirs::from("", "", "dbc")?
                .data_dir()
                .join("trust.toml"),
        )
    }

    /// The trust state of `library_dir` whose `approvals.toml` reads
    /// `approvals_src`. A directory that cannot be canonicalised, or whose
    /// canonical path is not valid UTF-8, is [`TrustState::Untrusted`].
    ///
    /// `approvals_src` must be the exact text the caller goes on to parse;
    /// prefer [`load_effective_approvals`](Self::load_effective_approvals),
    /// which guarantees it.
    #[must_use]
    pub fn state(&self, library_dir: &Path, approvals_src: &str) -> TrustState {
        let Ok(dir) = std::fs::canonicalize(library_dir) else {
            return TrustState::Untrusted;
        };
        if dir.to_str().is_none() {
            return TrustState::Untrusted;
        }
        if let Some(personal) = &self.personal_dir {
            let personal = std::fs::canonicalize(personal).unwrap_or_else(|_| personal.clone());
            if personal == dir {
                return TrustState::Personal;
            }
        }
        match self.entries.get(&dir) {
            None => TrustState::Untrusted,
            Some((hash, _)) if *hash == sha256_text(approvals_src.as_bytes()) => {
                TrustState::Trusted
            }
            Some((_, snapshot)) => TrustState::Changed {
                previous: snapshot.clone(),
            },
        }
    }

    /// Computes the trust state of `library_dir` from `approvals_src`, parses
    /// that same text and returns the state with the approvals that may be
    /// used (see [`effective_approvals`]).
    ///
    /// # Errors
    ///
    /// [`ScriptError::Approvals`] if `approvals_src` is not a valid approvals
    /// file.
    pub fn load_effective_approvals(
        &self,
        library_dir: &Path,
        approvals_src: &str,
    ) -> Result<(TrustState, ApprovalsFile), ScriptError> {
        let state = self.state(library_dir, approvals_src);
        let file = parse_approvals(approvals_src)?;
        let effective = effective_approvals(&state, file);
        Ok((state, effective))
    }

    /// Trusts `library_dir` as it is now (`approvals_src`) and saves the store.
    ///
    /// # Errors
    ///
    /// [`ScriptError::Io`] if the directory cannot be canonicalised, its
    /// canonical path is not valid UTF-8 (kind `InvalidInput`), or the file
    /// cannot be written. The in-memory store is unchanged on failure.
    pub fn trust(&mut self, library_dir: &Path, approvals_src: &str) -> Result<(), ScriptError> {
        let dir = std::fs::canonicalize(library_dir)?;
        if dir.to_str().is_none() {
            return Err(ScriptError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "library paths must be valid UTF-8",
            )));
        }
        let value = (
            sha256_text(approvals_src.as_bytes()),
            approvals_src.to_owned(),
        );
        let previous = self.entries.insert(dir.clone(), value);
        self.save_or_revert(&dir, previous)
    }

    /// Removes trust for `library_dir` and saves the store. A directory that
    /// was never trusted is not an error.
    ///
    /// # Errors
    ///
    /// [`ScriptError::Io`] if the directory cannot be canonicalised or the
    /// file cannot be written.
    pub fn untrust(&mut self, library_dir: &Path) -> Result<(), ScriptError> {
        let dir = std::fs::canonicalize(library_dir)?;
        let previous = self.entries.remove(&dir);
        self.save_or_revert(&dir, previous)
    }

    fn save_or_revert(
        &mut self,
        dir: &Path,
        previous: Option<(String, String)>,
    ) -> Result<(), ScriptError> {
        let result = self.save();
        if result.is_err() {
            match previous {
                Some(v) => self.entries.insert(dir.to_owned(), v),
                None => self.entries.remove(dir),
            };
        }
        result.map_err(ScriptError::Io)
    }

    fn save(&self) -> std::io::Result<()> {
        let file = TrustFile {
            libraries: self
                .entries
                .iter()
                .map(|(path, (sha256, snapshot))| Entry {
                    path: path.clone(),
                    sha256: sha256.clone(),
                    snapshot: snapshot.clone(),
                })
                .collect(),
        };
        let text = toml::to_string_pretty(&file)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
        write_private(&self.path, text.as_bytes())
    }
}

/// Atomically replaces `path` with `bytes`, mode 0600, creating the parent
/// directory 0700. Mirrors the vault's write (kept separate: the vault's is
/// tied to its error type and no-clobber option).
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    if !parent.exists() {
        create_private_dir(parent)?;
    }
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    set_private_mode(tmp.as_file())?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

#[cfg(unix)]
fn set_private_mode(file: &std::fs::File) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn set_private_mode(_file: &std::fs::File) -> std::io::Result<()> {
    Ok(())
}

/// The approvals that may be used given a library's trust `state`: all of
/// them for [`TrustState::Personal`] and [`TrustState::Trusted`], none
/// otherwise. `state` must have been computed from the same text `file` was
/// parsed from; [`TrustStore::load_effective_approvals`] does both.
#[must_use]
pub fn effective_approvals(state: &TrustState, file: ApprovalsFile) -> ApprovalsFile {
    match state {
        TrustState::Personal | TrustState::Trusted => file,
        TrustState::Untrusted | TrustState::Changed { .. } => ApprovalsFile::default(),
    }
}
