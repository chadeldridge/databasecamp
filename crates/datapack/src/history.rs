//! Append-only JSON Lines query history with secret redaction and rotation.
//!
//! Entries are written to `<data_dir>/history.jsonl` with mode `0600`. When the
//! file reaches or would exceed its byte limit (10 MiB by default), it is
//! renamed to `history.1.jsonl` and a fresh file is started. Secret variable
//! values are always stored as `None` with `secret: true`.

use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use datagear::AccessMode;
use datagear::template::VarDecl;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};

/// Default rotation limit: 10 MiB.
const DEFAULT_MAX_BYTES: u64 = 10 * 1024 * 1024;

/// One recorded query or script execution.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct HistoryEntry {
    /// RFC 3339 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`).
    pub at: String,
    /// Connection profile name.
    pub connection: String,
    /// Access mode under which the run executed (or was denied).
    pub login_mode: AccessMode,
    /// SQL text that was executed or attempted.
    pub sql: String,
    /// Saved script id, if this was a script run.
    pub script: Option<String>,
    /// Script fingerprint, if this was a script run.
    pub fingerprint: Option<String>,
    /// Approver recorded on an approved run, if any.
    pub approved_by: Option<String>,
    /// Whether the approval's effect was verified by the classifier.
    pub verified: Option<bool>,
    /// Variable names and non-secret values supplied to a script run.
    pub vars: Vec<HistoryVar>,
    /// Outcome of the execution attempt.
    pub outcome: HistoryOutcome,
    /// Wall-clock duration in milliseconds.
    pub elapsed_ms: u64,
}

/// One variable entry in a [`HistoryEntry`].
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct HistoryVar {
    /// Variable name.
    pub name: String,
    /// Supplied value, or `None` if secret or omitted.
    pub value: Option<String>,
    /// Whether the variable is marked secret in the script header.
    pub secret: bool,
}

/// Outcome of a recorded query or script run.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum HistoryOutcome {
    /// The query succeeded.
    Ok {
        /// Number of rows returned or affected.
        rows: u64,
    },
    /// Execution failed with an error.
    Error {
        /// Display message (must not contain secrets).
        message: String,
    },
    /// The guard denied execution.
    Denied {
        /// Reason for denial.
        reason: String,
    },
}

/// Append-only JSON Lines store for [`HistoryEntry`] records.
#[derive(Clone, Debug)]
pub struct HistoryStore {
    path: PathBuf,
    max_bytes: u64,
}

impl HistoryStore {
    /// Opens a history store at `path` with the default 10 MiB rotation limit.
    #[must_use]
    pub fn open(path: PathBuf) -> Self {
        Self::with_limit(path, DEFAULT_MAX_BYTES)
    }

    /// Opens a history store at `path` that rotates at `max_bytes`.
    #[must_use]
    pub fn with_limit(path: PathBuf, max_bytes: u64) -> Self {
        Self { path, max_bytes }
    }

    /// Returns the default history file path, `<data_dir>/history.jsonl`.
    #[must_use]
    pub fn default_path() -> Option<PathBuf> {
        Some(
            crate::paths::project_dirs()?
                .data_dir()
                .join("history.jsonl"),
        )
    }

    /// Appends `entry` as a single JSON line, rotating first if needed.
    ///
    /// Creates the parent directory if missing (mode `0700` on Unix) and opens
    /// the file with `O_APPEND | O_CREATE` (mode `0600` on Unix).
    ///
    /// # Errors
    ///
    /// Returns an [`io::Error`] if serialisation, directory creation, rotation,
    /// opening, or writing fails.
    pub fn append(&self, entry: &HistoryEntry) -> Result<(), io::Error> {
        let mut line = serde_json::to_string(entry)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        line.push('\n');

        let parent = parent_dir(&self.path);
        if !parent.exists() {
            create_private_dir(parent)?;
        }

        let line_len = u64::try_from(line.len()).unwrap_or(u64::MAX);
        match std::fs::metadata(&self.path) {
            Ok(meta) => {
                let size = meta.len();
                if size > 0
                    && (size >= self.max_bytes || size.saturating_add(line_len) > self.max_bytes)
                {
                    std::fs::rename(&self.path, self.rotated_path())?;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }

        let mut file = open_append_private(&self.path)?;
        file.write_all(line.as_bytes())
    }

    /// Reads up to `limit` most recent entries, newest first.
    ///
    /// Unparsable lines (including invalid UTF-8) are skipped. A missing file
    /// returns an empty vector.
    ///
    /// # Errors
    ///
    /// Returns an [`io::Error`] if the file exists but cannot be read.
    pub fn recent(&self, limit: usize) -> Result<Vec<HistoryEntry>, io::Error> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let bytes = match std::fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let entries = bytes
            .split(|&b| b == b'\n')
            .rev()
            .filter_map(|raw| {
                let line = raw.strip_suffix(b"\r").unwrap_or(raw);
                if line.is_empty() {
                    return None;
                }
                serde_json::from_slice::<HistoryEntry>(line).ok()
            })
            .take(limit)
            .collect();
        Ok(entries)
    }

    fn rotated_path(&self) -> PathBuf {
        let parent = parent_dir(&self.path);
        let file_name = match (self.path.file_stem(), self.path.extension()) {
            (Some(stem), Some(ext)) => {
                let mut name = stem.to_os_string();
                name.push(".1.");
                name.push(ext);
                name
            }
            (Some(stem), None) => {
                let mut name = stem.to_os_string();
                name.push(".1");
                name
            }
            _ => std::ffi::OsString::from("history.1.jsonl"),
        };
        parent.join(file_name)
    }
}

/// Converts declared script variables and supplied inputs into history records.
///
/// Variables declared with `secret = true` always record `value: None` and
/// `secret: true`; their input values are never exposed.
#[must_use]
pub fn history_vars(
    decls: &BTreeMap<String, VarDecl>,
    inputs: &BTreeMap<String, SecretString>,
) -> Vec<HistoryVar> {
    decls
        .iter()
        .map(|(name, decl)| {
            if decl.secret {
                HistoryVar {
                    name: name.clone(),
                    value: None,
                    secret: true,
                }
            } else {
                HistoryVar {
                    name: name.clone(),
                    value: inputs.get(name).map(|v| v.expose_secret().to_owned()),
                    secret: false,
                }
            }
        })
        .collect()
}

/// Formats `time` as an RFC 3339 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`).
#[must_use]
pub fn format_utc(time: SystemTime) -> String {
    let secs = match time.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        Err(e) => {
            let d = e.duration();
            let s = i64::try_from(d.as_secs()).unwrap_or(i64::MAX);
            if d.subsec_nanos() > 0 {
                s.saturating_add(1).saturating_neg()
            } else {
                s.saturating_neg()
            }
        }
    };
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Converts days since 1970-01-01 to proleptic Gregorian `(year, month, day)`.
///
/// Uses Howard Hinnant's `civil_from_days` algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    // Ranges guarantee `m` is in 1..=12 and `d` is in 1..=31.
    let month = u32::try_from(m).unwrap_or(1);
    let day = u32::try_from(d).unwrap_or(1);
    (year, month, day)
}

fn parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)
}

#[cfg(unix)]
fn open_append_private(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_append_private(path: &Path) -> io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}
