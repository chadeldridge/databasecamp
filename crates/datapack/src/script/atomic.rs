//! Atomic file replacement in a target directory.

use std::io::Write as _;
use std::path::Path;

/// Atomically replaces `path` with `bytes` via a temporary file in the same
/// directory, `sync_all`, and `persist`.
///
/// When `mode` is `Some(m)` on Unix, the temporary file is given mode `m`; if
/// `m` grants no group or other permissions (`m & 0o077 == 0`), missing parent
/// directories are created with mode `0o700`.
///
/// When `mode` is `None`, missing parent directories are created normally via
/// [`std::fs::create_dir_all`], and on Unix the existing file's permission
/// bits are preserved (or `0o644` when creating a new file).
///
/// # Errors
///
/// Returns any I/O error from creating the parent directory, reading existing
/// permissions, creating/writing/syncing the temporary file, or persisting it.
pub fn write_atomic(path: &Path, bytes: &[u8], mode: Option<u32>) -> std::io::Result<()> {
    write_atomic_inner(path, bytes, mode, false)
}

/// Atomically creates `path` with `bytes` without replacing an existing file.
///
/// Semantics match [`write_atomic`], except `persist_noclobber` is used so an
/// existing file is left untouched and [`std::io::ErrorKind::AlreadyExists`] is
/// returned instead.
///
/// # Errors
///
/// Returns any I/O error from creating the parent directory, reading existing
/// permissions, creating/writing/syncing the temporary file, or persisting it
/// (including [`std::io::ErrorKind::AlreadyExists`] if `path` already exists).
pub fn write_atomic_noclobber(path: &Path, bytes: &[u8], mode: Option<u32>) -> std::io::Result<()> {
    write_atomic_inner(path, bytes, mode, true)
}

fn write_atomic_inner(
    path: &Path,
    bytes: &[u8],
    mode: Option<u32>,
    no_clobber: bool,
) -> std::io::Result<()> {
    let parent = parent_dir(path);
    if !parent.exists() {
        if mode.is_some_and(|m| m.trailing_zeros() >= 6) {
            create_private_dir(parent)?;
        } else {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    apply_mode(tmp.as_file(), path, mode)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    if no_clobber {
        tmp.persist_noclobber(path).map_err(|e| e.error)?;
    } else {
        tmp.persist(path).map_err(|e| e.error)?;
    }
    Ok(())
}

pub(crate) fn parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

#[cfg(unix)]
pub(crate) fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
pub(crate) fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

#[cfg(unix)]
fn apply_mode(file: &std::fs::File, path: &Path, mode: Option<u32>) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let target_mode = match mode {
        Some(m) => m,
        None => match std::fs::metadata(path) {
            Ok(meta) => meta.permissions().mode() & 0o777,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0o644,
            Err(e) => return Err(e),
        },
    };
    file.set_permissions(std::fs::Permissions::from_mode(target_mode))
}

#[cfg(not(unix))]
fn apply_mode(_file: &std::fs::File, _path: &Path, _mode: Option<u32>) -> std::io::Result<()> {
    Ok(())
}
