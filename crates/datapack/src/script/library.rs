//! Scanning and loading saved script libraries from disk.
//!
//! A library is a directory holding `*.sql` files up to eight levels deep and
//! an optional `approvals.toml` at its root. Hidden entries (names starting with
//! `.`) and symlinks are skipped while walking the tree.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use super::{Approval, ApprovalsFile, ScriptFile, TrustState, TrustStore, parse_script};

const MAX_DEPTH: usize = 8;
const PERSONAL_LABEL: &str = "personal";
const APPROVALS_FILE: &str = "approvals.toml";

/// Whether a script library is the user's personal folder or a shared one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LibraryKind {
    /// The user's own script directory; approvals need no trust step.
    Personal,
    /// A shared script directory; approvals must be trusted before taking effect.
    Shared,
}

/// A configured script library directory and its assigned label.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LibraryRef {
    /// Label used as the script id prefix (`personal` for personal, folder name for shared).
    pub label: String,
    /// Root directory of the library.
    pub dir: PathBuf,
    /// Whether this is the personal library or a shared library.
    pub kind: LibraryKind,
}

/// One `.sql` file discovered in a script library.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LibraryScript {
    /// Script id: `<label>/<relative path without .sql>`, using `/` separators.
    pub id: String,
    /// Full path to the `.sql` file on disk.
    pub path: PathBuf,
    /// Parsed script header and body, or a Display-only error message (never file contents).
    pub file: Result<ScriptFile, String>,
}

/// A script library loaded from disk with its trust state and effective approvals.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LoadedLibrary {
    /// The library reference that was loaded.
    pub lib: LibraryRef,
    /// Discovered `.sql` files, sorted by `id`.
    pub scripts: Vec<LibraryScript>,
    /// Trust state computed against `approvals_src`.
    pub trust: TrustState,
    /// Effective approvals for this library (empty unless personal/trusted and valid).
    pub approvals: ApprovalsFile,
    /// Raw contents of `approvals.toml`, if present and readable.
    pub approvals_src: Option<String>,
    /// Error reading or parsing `approvals.toml`, if any.
    pub approvals_error: Option<String>,
}

/// The default personal script library directory, `<data_dir>/scripts`.
#[must_use]
pub fn personal_library_dir() -> Option<PathBuf> {
    Some(crate::paths::project_dirs()?.data_dir().join("scripts"))
}

/// Builds library references with unique labels.
///
/// The personal library, if given, comes first with label `personal`. Shared
/// libraries use their folder's file name; duplicate labels get `-2`, `-3`, …
/// suffixes.
#[must_use]
pub fn library_refs(personal: Option<&Path>, shared: &[PathBuf]) -> Vec<LibraryRef> {
    let mut seen = HashSet::new();
    let mut refs = Vec::with_capacity(usize::from(personal.is_some()) + shared.len());
    if let Some(dir) = personal {
        seen.insert(PERSONAL_LABEL.to_owned());
        refs.push(LibraryRef {
            label: PERSONAL_LABEL.to_owned(),
            dir: dir.to_owned(),
            kind: LibraryKind::Personal,
        });
    }
    for dir in shared {
        let base = dir.file_name().map_or_else(
            || "library".to_owned(),
            |n| n.to_string_lossy().into_owned(),
        );
        let label = unique_label(&mut seen, &base);
        refs.push(LibraryRef {
            label,
            dir: dir.clone(),
            kind: LibraryKind::Shared,
        });
    }
    refs
}

fn unique_label(seen: &mut HashSet<String>, base: &str) -> String {
    if seen.insert(base.to_owned()) {
        return base.to_owned();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}-{n}");
        if seen.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

/// Scans and loads a single script library without failing as a whole.
///
/// Walks `lib.dir` up to depth 8, skipping symlinks and hidden entries (names
/// starting with `.`). Individual file read/parse failures are recorded on the
/// corresponding [`LibraryScript::file`] as Display-only messages.
#[must_use]
pub fn load_library(lib: &LibraryRef, trust: &TrustStore) -> LoadedLibrary {
    let mut scripts = Vec::new();
    walk_dir(lib, &lib.dir, 1, &mut scripts);
    scripts.sort_by(|a, b| a.id.cmp(&b.id));

    let default_trust = match lib.kind {
        LibraryKind::Personal => TrustState::Personal,
        LibraryKind::Shared => TrustState::Untrusted,
    };
    let approvals_path = lib.dir.join(APPROVALS_FILE);
    let (trust_state, approvals, approvals_src, approvals_error) =
        match std::fs::read_to_string(&approvals_path) {
            Ok(src) => match trust.load_effective_approvals(&lib.dir, &src) {
                Ok((st, file)) => (st, file, Some(src), None),
                Err(e) => {
                    let st = trust.state(&lib.dir, &src);
                    (st, ApprovalsFile::default(), Some(src), Some(e.to_string()))
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                (default_trust, ApprovalsFile::default(), None, None)
            }
            Err(e) => (
                default_trust,
                ApprovalsFile::default(),
                None,
                Some(e.to_string()),
            ),
        };

    LoadedLibrary {
        lib: lib.clone(),
        scripts,
        trust: trust_state,
        approvals,
        approvals_src,
        approvals_error,
    }
}

fn walk_dir(lib: &LibraryRef, dir: &Path, depth: usize, out: &mut Vec<LibraryScript>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let file_type = meta.file_type();
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if depth < MAX_DEPTH {
                walk_dir(lib, &path, depth + 1, out);
            }
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("sql") {
            continue;
        }
        let id = script_id(lib, &path);
        let file = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|src| parse_script(&src).map_err(|e| e.to_string()));
        out.push(LibraryScript { id, path, file });
    }
}

fn script_id(lib: &LibraryRef, path: &Path) -> String {
    let rel = path.strip_prefix(&lib.dir).unwrap_or(path);
    let mut parts = Vec::new();
    for component in rel.components() {
        if let Component::Normal(name) = component {
            parts.push(name.to_string_lossy().into_owned());
        }
    }
    let joined = parts.join("/");
    let stem = joined.strip_suffix(".sql").unwrap_or(&joined);
    format!("{}/{stem}", lib.label)
}

/// Collects effective approvals from personal and trusted libraries, in library order.
#[must_use]
pub fn all_effective_approvals(libs: &[LoadedLibrary]) -> Vec<Approval> {
    libs.iter()
        .filter(|lib| matches!(lib.trust, TrustState::Personal | TrustState::Trusted))
        .flat_map(|lib| lib.approvals.approvals.iter().cloned())
        .collect()
}
