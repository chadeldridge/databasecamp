//! Variable input form state and key handling for running saved scripts.

use std::{collections::BTreeMap, fmt, path::PathBuf, time::Instant};

use datagear::ExecOpts;
use datagear::template::{VarDecl, parse_value};
use datapack::script::parse_script;
use secrecy::SecretString;
use unicode_segmentation::UnicodeSegmentation;
use zeroize::Zeroizing;

use crate::editor::TabOrigin;
use crate::effect::Effect;
use crate::input::{Key, KeyCode};
use crate::state::{Overlay, RunState, State};

const ALREADY_RUNNING: &str = "a query is already running — F8 cancels";
const DIRTY_NOTICE: &str = "running saved version";

/// Single variable input field inside [`VarFormState`].
#[derive(Clone, PartialEq, Eq)]
pub struct VarField {
    pub name: String,
    pub decl: VarDecl,
    pub input: Zeroizing<String>,
    pub dirty: bool,
    pub error: Option<String>,
}

impl VarField {
    /// Returns the displayed value, masking each grapheme as `•` when secret.
    #[must_use]
    pub fn display_value(&self) -> String {
        if self.decl.secret {
            "•".repeat(self.input.graphemes(true).count())
        } else {
            (*self.input).clone()
        }
    }

    fn effective(&self) -> Option<&str> {
        (self.dirty || !self.input.is_empty()).then_some(self.input.as_str())
    }
}

impl fmt::Debug for VarField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let input = if self.decl.secret {
            "<redacted>"
        } else {
            self.input.as_str()
        };
        f.debug_struct("VarField")
            .field("name", &self.name)
            .field("decl", &self.decl)
            .field("input", &input)
            .field("dirty", &self.dirty)
            .field("error", &self.error)
            .finish()
    }
}

/// Headless state for the saved-script variable input form overlay.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VarFormState {
    pub script_id: String,
    pub path: PathBuf,
    pub fields: Vec<VarField>,
    pub focus: usize,
}

impl VarFormState {
    /// Builds a fresh form for `script_id` at `path` from its declared variables.
    #[must_use]
    pub fn new(script_id: String, path: PathBuf, vars: &BTreeMap<String, VarDecl>) -> Self {
        let fields = vars
            .iter()
            .map(|(n, d)| VarField {
                name: n.clone(),
                decl: d.clone(),
                input: Zeroizing::new(String::new()),
                dirty: false,
                error: None,
            })
            .collect();
        Self {
            script_id,
            path,
            fields,
            focus: 0,
        }
    }

    /// Validates every field with [`parse_value`], moving focus to the first error.
    pub fn validate(&mut self) -> bool {
        let mut first = None;
        for (i, f) in self.fields.iter_mut().enumerate() {
            match parse_value(&f.name, &f.decl, f.effective()) {
                Ok(_) => f.error = None,
                Err(e) => {
                    f.error = Some(e.to_string());
                    first.get_or_insert(i);
                }
            }
        }
        first.is_none_or(|i| {
            self.focus = i;
            false
        })
    }

    /// Collects non-defaulted variable inputs (omitting untouched empty fields).
    #[must_use]
    pub fn inputs(&self) -> BTreeMap<String, SecretString> {
        self.fields
            .iter()
            .filter_map(|f| Some((f.name.clone(), SecretString::from(f.effective()?))))
            .collect()
    }
}

/// Resolves `run-script [id]`, opening the variable form or starting execution directly.
pub(crate) fn open_or_run(s: &mut State, arg: Option<&str>, now: Instant) -> Vec<Effect> {
    if matches!(s.run, RunState::Running { .. }) {
        s.status.set_warn(ALREADY_RUNNING);
        return Vec::new();
    }
    let res = resolve_script(s, arg);
    let (id, path, file, dirty) = match res {
        Ok(v) => v,
        Err(e) => {
            s.status.set_error(e);
            return Vec::new();
        }
    };
    if file.vars.is_empty() {
        return start_run(s, id, path, BTreeMap::new(), dirty, now);
    }
    s.overlay = Overlay::VarForm(VarFormState::new(id, path, &file.vars));
    if dirty {
        s.status.set_info(DIRTY_NOTICE);
    }
    Vec::new()
}

fn resolve_script(
    s: &State,
    arg: Option<&str>,
) -> Result<(String, PathBuf, datapack::script::ScriptFile, bool), String> {
    let (id, from_tab) = match (arg, &s.editor.tabs[s.editor.active].origin) {
        (Some(id), _) => (id.to_owned(), false),
        (None, TabOrigin::Script { id, .. }) => (id.clone(), true),
        (None, _) => return Err("run-script needs a script id or script tab".into()),
    };
    let (_, sc) = s
        .scripts
        .find(&id)
        .ok_or_else(|| format!("script `{id}` not found"))?;
    let file = sc.file.clone().map_err(|e| format!("{id}: {e}"))?;
    let buf = s.editor.current().buffer.text();
    let dirty = from_tab && parse_script(&buf).map_or(true, |b| b != file);
    Ok((id, sc.path.clone(), file, dirty))
}

/// Handles keyboard input while [`Overlay::VarForm`] is active.
pub(crate) fn handle_key(s: &mut State, key: Key, now: Instant) -> Vec<Effect> {
    let Overlay::VarForm(mut form) = std::mem::take(&mut s.overlay) else {
        return Vec::new();
    };
    let (m, last) = (key.mods, form.fields.len().saturating_sub(1));
    let plain = !m.ctrl && !m.alt && !m.super_;
    let submit = (m.ctrl && !m.alt && !m.super_) || (plain && form.focus >= last);
    match key.code {
        KeyCode::Esc => return Vec::new(),
        KeyCode::Enter if submit => {
            if form.validate() && !matches!(s.run, RunState::Running { .. }) {
                let dirty = s
                    .status
                    .message
                    .as_ref()
                    .is_some_and(|x| x.text.contains(DIRTY_NOTICE));
                let inputs = form.inputs();
                return start_run(s, form.script_id, form.path, inputs, dirty, now);
            }
            if matches!(s.run, RunState::Running { .. }) {
                s.status.set_warn(ALREADY_RUNNING);
            }
        }
        KeyCode::BackTab | KeyCode::Up | KeyCode::Tab if key.code != KeyCode::Tab || m.shift => {
            form.focus = form.focus.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Tab | KeyCode::Enter if plain && !form.fields.is_empty() => {
            form.focus = (form.focus + 1).min(last);
        }
        KeyCode::Backspace => {
            if let Some(f) = form.fields.get_mut(form.focus) {
                if let Some((i, _)) = f.input.grapheme_indices(true).next_back() {
                    f.input.truncate(i);
                }
                (f.dirty, f.error) = (true, None);
            }
        }
        KeyCode::Char(c) if plain && !c.is_control() => {
            if let Some(f) = form.fields.get_mut(form.focus) {
                f.input.push(c);
                (f.dirty, f.error) = (true, None);
            }
        }
        _ => {}
    }
    s.overlay = Overlay::VarForm(form);
    Vec::new()
}

fn start_run(
    s: &mut State,
    script_id: String,
    path: PathBuf,
    inputs: BTreeMap<String, SecretString>,
    dirty: bool,
    now: Instant,
) -> Vec<Effect> {
    s.run = RunState::Running { started: now };
    if dirty {
        s.status.set_info(DIRTY_NOTICE);
    } else {
        s.status.clear();
    }
    let opts = ExecOpts {
        max_rows: s.settings.max_rows,
    };
    vec![Effect::RunScript {
        script_id,
        path,
        inputs,
        opts,
    }]
}
