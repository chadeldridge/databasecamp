//! Approval review overlay state, commands, and key handling.

use crate::state::{Conn, Overlay, State};
use crate::{editor::TabOrigin, effect::Effect, input::Key, input::KeyCode, scripts::browser};
use datagear::{AccessMode, Classified, template::VarDecl};
use datapack::script::{Fingerprint, load_script, parse_script, prepare};
use std::{collections::BTreeMap, path::PathBuf};

/// Mandatory notice shown on every overlay that grants or explains an approval.
pub const SAFEGUARD_NOTICE: &str = "Approvals and access modes are application safeguards, not database permissions. Anyone who can edit these files can change them; use database logins and grants for real access control.";

/// Interactive field focus within [`ApproveState`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ApproveField {
    Modes,
    Connections,
    Environments,
    ApprovedBy,
    Note,
    Confirm,
}

/// Headless state for the script approval review overlay.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ApproveState {
    pub script_id: String,
    pub lib_dir: PathBuf,
    pub sql: String,
    pub statements: Vec<Classified>,
    pub vars: BTreeMap<String, VarDecl>,
    pub fingerprint: Fingerprint,
    pub modes: Vec<AccessMode>,
    pub connections: Vec<String>,
    pub environments: Vec<String>,
    pub approved_by: String,
    pub note: String,
    pub focus: ApproveField,
    pub confirm: bool,
}

/// Un-stamped approval payload emitted by [`crate::update()`] before the runtime sets `approved_at`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ApprovalDraft {
    pub script: String,
    pub fingerprint: Fingerprint,
    pub modes: Vec<AccessMode>,
    pub connections: Vec<String>,
    pub environments: Vec<String>,
    pub approved_by: String,
    pub note: Option<String>,
}

pub(crate) fn request(s: &mut State, approve: bool) -> Vec<Effect> {
    let res = (|| {
        let Conn::Connected(info) = &s.conn else {
            return Err("not connected".into());
        };
        let tab = &s.editor.tabs[s.editor.active];
        let TabOrigin::Script { id, path, .. } = &tab.origin else {
            let cmd = if approve {
                "approve-script"
            } else {
                "revoke-approval"
            };
            return Err(format!("{cmd} requires an active saved script tab"));
        };
        let (lib, sc) = s
            .scripts
            .find(id)
            .ok_or_else(|| format!("library for `{id}` is not loaded"))?;
        let lib_dir = lib.lib.dir.clone();
        if !approve {
            let dialect = browser::current_dialect(&s.conn).ok_or("unsupported session dialect")?;
            let file = sc.file.as_ref().map_err(|e| format!("{id}: {e}"))?;
            let prep = load_script(&browser::script_text(file), &dialect)
                .and_then(|loaded| prepare(loaded, &dialect))
                .map_err(|e| e.to_string())?;
            return Ok(Effect::RevokeApproval {
                lib_dir,
                fingerprint: prep.fingerprint().clone(),
            });
        }
        let body = tab.editor.buffer.text();
        if tab.dirty_since.is_some()
            || sc
                .file
                .as_ref()
                .ok()
                .is_some_and(|file| parse_script(&body).ok().as_ref() != Some(file))
        {
            return Err("save the script first".into());
        }
        Ok(Effect::PrepareApproval {
            tab: tab.id,
            script_id: id.clone(),
            path: path.clone(),
            lib_dir,
            profile: info.profile.clone(),
            environment: info.environment.clone(),
            mode: info.mode,
        })
    })();
    match res {
        Ok(fx) => vec![fx],
        Err(e) => {
            s.status.set_error(e);
            Vec::new()
        }
    }
}

pub(crate) fn handle_key(s: &mut State, key: Key) -> Vec<Effect> {
    use ApproveField::{ApprovedBy, Confirm, Connections, Environments, Modes, Note};
    use KeyCode::{BackTab, Down, Enter, Esc, Tab, Up};
    const ALL: [ApproveField; 6] = [Modes, Connections, Environments, ApprovedBy, Note, Confirm];
    let Overlay::Approve(mut ap) = std::mem::take(&mut s.overlay) else {
        return Vec::new();
    };
    let plain = !key.mods.ctrl && !key.mods.alt && !key.mods.super_;
    let idx = ALL.iter().position(|&x| x == ap.focus).unwrap_or(0);
    let (prev, next) = (ALL[idx.saturating_sub(1)], ALL[(idx + 1).min(5)]);
    match key.code {
        Esc => return Vec::new(),
        BackTab | Up => (ap.focus, ap.confirm) = (prev, false),
        Tab if key.mods.shift => (ap.focus, ap.confirm) = (prev, false),
        Down | Tab if plain => (ap.focus, ap.confirm) = (next, false),
        Enter if plain && ap.focus != Confirm => (ap.focus, ap.confirm) = (next, false),
        Enter if plain && ap.confirm => match build_approval(&ap) {
            Ok(approval) => {
                return vec![Effect::WriteApproval {
                    lib_dir: ap.lib_dir,
                    approval,
                }];
            }
            Err(e) => s.status.set_error(e),
        },
        code if plain => edit_field(&mut ap, code),
        _ => {}
    }
    s.overlay = Overlay::Approve(ap);
    Vec::new()
}

pub(crate) fn reload_and_check(s: &mut State, msg: String) -> Vec<Effect> {
    s.status.set_info(msg);
    s.scripts.loading = true;
    std::iter::once(Effect::LoadLibraries)
        .chain(s.editor.tabs.iter().filter_map(|t| match &t.origin {
            TabOrigin::Script { approved_fps, .. } => Some(Effect::CheckScript {
                tab: t.id,
                text: t.editor.buffer.text(),
                approved_fps: approved_fps.clone(),
            }),
            _ => None,
        }))
        .collect()
}

fn edit_field(ap: &mut ApproveState, code: KeyCode) {
    use ApproveField::{ApprovedBy, Confirm, Connections, Environments, Modes, Note};
    match ap.focus {
        Modes => {
            if code == KeyCode::Backspace {
                ap.modes.pop();
            } else if let KeyCode::Char(c) = code
                && let Some(m) = ['v', 'e', 'm', 'a']
                    .iter()
                    .position(|&k| k == c.to_ascii_lowercase())
                    .map(|i| AccessMode::ALL[i])
            {
                if let Some(i) = ap.modes.iter().position(|&x| x == m) {
                    ap.modes.remove(i);
                } else {
                    ap.modes.push(m);
                    ap.modes.sort();
                }
            }
        }
        Connections | Environments => {
            let xs = if ap.focus == Connections {
                &mut ap.connections
            } else {
                &mut ap.environments
            };
            match code {
                KeyCode::Char(',') => xs.push(String::new()),
                KeyCode::Backspace
                    if xs
                        .last_mut()
                        .is_some_and(|l| l.pop().is_none() || l.is_empty()) =>
                {
                    xs.pop();
                }
                KeyCode::Char(c) if !c.is_control() => match xs.last_mut() {
                    Some(l) => l.push(c),
                    None => xs.push(c.into()),
                },
                _ => {}
            }
        }
        ApprovedBy | Note => {
            let b = if ap.focus == ApprovedBy {
                &mut ap.approved_by
            } else {
                &mut ap.note
            };
            if code == KeyCode::Backspace {
                b.pop();
            } else if let KeyCode::Char(c) = code
                && !c.is_control()
            {
                b.push(c);
            }
        }
        Confirm if matches!(code, KeyCode::Char('y' | 'Y')) => ap.confirm = true,
        Confirm if matches!(code, KeyCode::Char('n' | 'N') | KeyCode::Backspace) => {
            ap.confirm = false;
        }
        Confirm => {}
    }
}

fn build_approval(ap: &ApproveState) -> Result<ApprovalDraft, &'static str> {
    let cl = |xs: &[String]| -> Vec<String> {
        xs.iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(Into::into)
            .collect()
    };
    let (connections, environments) = (cl(&ap.connections), cl(&ap.environments));
    if ap.modes.is_empty() || (connections.is_empty() && environments.is_empty()) {
        return Err("an approval needs at least one mode and one connection or environment");
    }
    let rel = ap.script_id.split_once('/').map_or(&*ap.script_id, |x| x.1);
    let script = format!("{}.sql", rel.strip_suffix(".sql").unwrap_or(rel));
    let note = (!ap.note.trim().is_empty()).then(|| ap.note.trim().into());
    Ok(ApprovalDraft {
        script,
        fingerprint: ap.fingerprint.clone(),
        modes: ap.modes.clone(),
        connections,
        environments,
        approved_by: ap.approved_by.trim().into(),
        note,
    })
}
