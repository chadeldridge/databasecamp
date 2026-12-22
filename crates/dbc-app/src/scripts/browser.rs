//! Script browser overlay state and matching helpers.

use std::collections::BTreeMap;

use datagear::sql::SqlDialect;
use datagear::template::VarDecl;
use datapack::script::{
    Fingerprint, LibraryScript, LoadedLibrary, ScriptFile, TrustState, load_script, prepare,
};
use serde::Serialize;

use crate::palette::fuzzy;
use crate::state::{Conn, State};

/// Headless state for the saved-scripts browser overlay.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ScriptBrowserState {
    pub query: String,
    pub selected: usize,
    pub matches: Vec<usize>,
}

/// One script paired with the library that owns it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ScriptEntry<'a> {
    pub library: &'a LoadedLibrary,
    pub script: &'a LibraryScript,
}

#[derive(Serialize)]
struct ScriptHeader<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,
    #[serde(skip_serializing_if = "str::is_empty")]
    dialect: &'a str,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    vars: &'a BTreeMap<String, VarDecl>,
}

impl ScriptBrowserState {
    /// Opens a fresh browser state listing every loaded script in library order.
    #[must_use]
    pub fn open(state: &State) -> Self {
        let mut browser = Self::default();
        browser.refresh(&state.scripts.libraries);
        browser
    }

    /// Recomputes [`Self::matches`] against `libraries` and resets [`Self::selected`] to `0`.
    pub fn refresh(&mut self, libraries: &[LoadedLibrary]) {
        let haystacks: Vec<String> = libraries
            .iter()
            .flat_map(|lib| lib.scripts.iter())
            .map(|s| match &s.file {
                Ok(file) if !file.name.is_empty() => format!("{} {}", s.id, file.name),
                _ => s.id.clone(),
            })
            .collect();
        let refs: Vec<&str> = haystacks.iter().map(String::as_str).collect();
        self.matches = fuzzy::rank(&self.query, &refs)
            .into_iter()
            .map(|(i, _)| i)
            .collect();
        self.selected = 0;
    }

    /// Moves selection up by one row, clamping at `0`.
    pub const fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Moves selection down by one row, clamping at the last match.
    pub fn move_down(&mut self) {
        if !self.matches.is_empty() {
            self.selected = (self.selected + 1).min(self.matches.len() - 1);
        }
    }

    /// Returns the currently highlighted entry from `all`, if any.
    #[must_use]
    pub fn selected_entry<'a>(&self, all: &[ScriptEntry<'a>]) -> Option<ScriptEntry<'a>> {
        all.get(*self.matches.get(self.selected)?).copied()
    }
}

/// Flattens every script across `state.scripts.libraries` in library order.
#[must_use]
pub fn entries(state: &State) -> Vec<ScriptEntry<'_>> {
    state
        .scripts
        .libraries
        .iter()
        .flat_map(|library| {
            library
                .scripts
                .iter()
                .map(move |script| ScriptEntry { library, script })
        })
        .collect()
}

/// Short display label for a library's [`TrustState`].
#[must_use]
pub const fn trust_badge(trust: &TrustState) -> &'static str {
    match trust {
        TrustState::Personal => "personal",
        TrustState::Trusted => "trusted",
        TrustState::Untrusted => "untrusted",
        TrustState::Changed { .. } => "changed",
    }
}

/// Returns the [`SqlDialect`] for the active connection, if known.
#[must_use]
pub fn current_dialect(conn: &Conn) -> Option<SqlDialect> {
    let Conn::Connected(info) = conn else {
        return None;
    };
    match info.driver.as_str() {
        "postgres" => Some(SqlDialect::postgres()),
        "mysql" => Some(SqlDialect::mysql()),
        "bigquery" => Some(SqlDialect::bigquery()),
        _ => None,
    }
}

/// Reconstructs the editable script text from a parsed [`ScriptFile`].
#[must_use]
pub fn script_text(file: &ScriptFile) -> String {
    if file.name.is_empty()
        && file.description.is_none()
        && file.dialect.is_empty()
        && file.vars.is_empty()
    {
        return file.body.clone();
    }
    let header = ScriptHeader {
        name: &file.name,
        description: file.description.as_deref(),
        dialect: &file.dialect,
        vars: &file.vars,
    };
    let Ok(toml) = toml::to_string_pretty(&header) else {
        return file.body.clone();
    };
    let mut out = String::from("-- dbc:script\n");
    for line in toml.lines() {
        out.push_str(if line.is_empty() { "--\n" } else { "-- " });
        if !line.is_empty() {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str(&file.body);
    out
}

/// Computes the script fingerprint for the active connection's dialect, if possible.
#[must_use]
pub fn script_fingerprint(text: &str, conn: &Conn) -> Option<Fingerprint> {
    let dialect = current_dialect(conn)?;
    let loaded = load_script(text, &dialect).ok()?;
    Some(prepare(loaded, &dialect).ok()?.fingerprint().clone())
}

/// Returns effective approval fingerprints matching `text` for the current dialect.
#[must_use]
pub fn matching_approved_fps(text: &str, state: &State) -> Vec<Fingerprint> {
    let Some(fp) = script_fingerprint(text, &state.conn) else {
        return Vec::new();
    };
    state
        .scripts
        .approvals
        .iter()
        .any(|a| a.fingerprint == fp)
        .then_some(fp)
        .into_iter()
        .collect()
}

/// Counts effective approvals in `entry`'s library matching the script and active connection.
#[must_use]
pub fn approval_count(entry: ScriptEntry<'_>, conn: &Conn) -> usize {
    let Conn::Connected(info) = conn else {
        return 0;
    };
    let Ok(file) = &entry.script.file else {
        return 0;
    };
    if entry.library.approvals.approvals.is_empty() {
        return 0;
    }
    let Some(fp) = script_fingerprint(&script_text(file), conn) else {
        return 0;
    };
    entry
        .library
        .approvals
        .approvals
        .iter()
        .filter(|a| {
            a.fingerprint == fp
                && (a.connections.contains(&info.profile)
                    || info
                        .environment
                        .as_ref()
                        .is_some_and(|env| a.environments.contains(env)))
        })
        .count()
}
