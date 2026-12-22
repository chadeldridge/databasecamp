//! Saving scripts and editing `approvals.toml` on disk.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use super::atomic::write_atomic;
use super::{Approval, ApprovalsFile, Fingerprint, ScriptError, parse_approvals, render_approvals};

const APPROVALS_FILE: &str = "approvals.toml";

/// Validates that `rel` is a safe relative `.sql` path inside a library.
fn validate_script_path(rel: &Path) -> Result<(), ScriptError> {
    if rel.as_os_str().is_empty() {
        return Err(ScriptError::InvalidPath {
            reason: "path is empty",
        });
    }
    if rel.is_absolute() {
        return Err(ScriptError::InvalidPath {
            reason: "path must be relative",
        });
    }
    for component in rel.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => {
                return Err(ScriptError::InvalidPath {
                    reason: "path must be relative",
                });
            }
            Component::ParentDir => {
                return Err(ScriptError::InvalidPath {
                    reason: "path must not contain `..`",
                });
            }
            Component::CurDir | Component::Normal(_) => {}
        }
    }
    if !matches!(rel.components().next_back(), Some(Component::Normal(_))) {
        return Err(ScriptError::InvalidPath {
            reason: "path must name a file",
        });
    }
    if rel.extension() != Some(OsStr::new("sql")) {
        return Err(ScriptError::InvalidPath {
            reason: "script path must have a `.sql` extension",
        });
    }
    Ok(())
}

/// Saves `text` to `lib_dir.join(rel)` atomically, creating missing
/// subdirectories and returning the full written path.
///
/// Rejects empty, absolute, root/prefix, or `..`-containing paths and any path
/// without a `.sql` extension with [`ScriptError::InvalidPath`]. Existing file
/// permissions are preserved on Unix; newly created files use `0o644`.
///
/// # Errors
///
/// [`ScriptError::InvalidPath`] when `rel` fails validation, or
/// [`ScriptError::Io`] on filesystem failure.
pub fn save_script(lib_dir: &Path, rel: &Path, text: &str) -> Result<PathBuf, ScriptError> {
    validate_script_path(rel)?;
    let path = lib_dir.join(rel);
    write_atomic(&path, text.as_bytes(), None)?;
    Ok(path)
}

/// Reads `<lib_dir>/approvals.toml`, returning `Ok(None)` if it does not exist.
///
/// # Errors
///
/// [`ScriptError::Io`] on any read error other than `NotFound`.
pub fn read_approvals_src(lib_dir: &Path) -> Result<Option<String>, ScriptError> {
    match std::fs::read_to_string(lib_dir.join(APPROVALS_FILE)) {
        Ok(src) => Ok(Some(src)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Appends `approval` to `<lib_dir>/approvals.toml` (creating the file if
/// missing), writes it atomically, and returns the new file text.
///
/// # Errors
///
/// [`ScriptError::Approvals`] if the existing file is malformed, or
/// [`ScriptError::Io`] on filesystem failure.
pub fn add_approval(lib_dir: &Path, approval: Approval) -> Result<String, ScriptError> {
    let mut file = match read_approvals_src(lib_dir)? {
        Some(src) => parse_approvals(&src)?,
        None => ApprovalsFile::default(),
    };
    file.approvals.push(approval);
    let text = render_approvals(&file);
    write_atomic(&lib_dir.join(APPROVALS_FILE), text.as_bytes(), None)?;
    Ok(text)
}

/// Removes every approval whose fingerprint equals `fp` from
/// `<lib_dir>/approvals.toml`, writing atomically only when at least one entry
/// is removed. Returns `(removed_count, current_text)`.
///
/// When no entry matches, the file on disk is left untouched (and is not
/// created if missing) and the returned text matches its existing contents (or
/// is empty if missing).
///
/// # Errors
///
/// [`ScriptError::Approvals`] if the existing file is malformed, or
/// [`ScriptError::Io`] on filesystem failure.
pub fn revoke_approvals(lib_dir: &Path, fp: &Fingerprint) -> Result<(usize, String), ScriptError> {
    let src = read_approvals_src(lib_dir)?;
    let mut file = match src.as_deref() {
        Some(text) => parse_approvals(text)?,
        None => ApprovalsFile::default(),
    };
    let before = file.approvals.len();
    file.approvals.retain(|a| a.fingerprint != *fp);
    let removed = before - file.approvals.len();
    if removed > 0 {
        let text = render_approvals(&file);
        write_atomic(&lib_dir.join(APPROVALS_FILE), text.as_bytes(), None)?;
        Ok((removed, text))
    } else {
        Ok((0, src.unwrap_or_default()))
    }
}
