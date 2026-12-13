//! Vim register storage for unnamed and named registers.

use std::collections::BTreeMap;

/// Paste geometry associated with a yanked or deleted [`Register`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum RegisterKind {
    /// Character-wise text inserted inline.
    Charwise,
    /// Whole-line text inserted above or below the current line.
    Linewise,
    /// Rectangular block text inserted column-wise.
    Blockwise,
}

/// Contents and geometry stored in a single Vim register.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Register {
    /// Stored text payload.
    pub text: String,
    /// Geometry deciding how `p`/`P` pastes this register.
    pub kind: RegisterKind,
}

/// Unnamed (`"`) and named (`a`–`z`) register bank.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub struct Registers {
    unnamed: Option<Register>,
    named: BTreeMap<char, Register>,
}

impl Registers {
    /// Creates an empty register bank.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            unnamed: None,
            named: BTreeMap::new(),
        }
    }

    /// Reads register `name` (`"` for unnamed, `a`–`z`/`A`–`Z` for named).
    #[must_use]
    pub fn get(&self, name: char) -> Option<&Register> {
        match name {
            '"' => self.unnamed.as_ref(),
            c if c.is_ascii_alphabetic() => self.named.get(&c.to_ascii_lowercase()),
            _ => None,
        }
    }

    /// Writes `reg` to register `name` (uppercase `A`–`Z` appends; named writes also update `"`).
    pub fn set(&mut self, name: char, reg: Register) {
        if name.is_ascii_uppercase() {
            return self.append(name, reg);
        }
        self.unnamed = Some(reg.clone());
        if name.is_ascii_lowercase() {
            self.named.insert(name, reg);
        }
    }

    /// Appends `reg` to named register `name` (case-insensitive) and updates `"`.
    pub fn append(&mut self, name: char, reg: Register) {
        let key = name.to_ascii_lowercase();
        let entry = if let Some(e) = self.named.get_mut(&key) {
            if e.kind == RegisterKind::Linewise || reg.kind == RegisterKind::Linewise {
                if !e.text.is_empty() && !e.text.ends_with('\n') {
                    e.text.push('\n');
                }
                e.kind = RegisterKind::Linewise;
            }
            e.text.push_str(&reg.text);
            e.clone()
        } else {
            self.named.insert(key, reg.clone());
            reg
        };
        self.unnamed = Some(entry);
    }
}
