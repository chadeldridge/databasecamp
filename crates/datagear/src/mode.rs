//! Access modes and the permission table.

use std::fmt;
use std::str::FromStr;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::error::ParseModeError;
use crate::statement::StatementKind;

/// How much a session may change.
///
/// The derived `Ord` is declaration order, used only so the type can key a
/// map. It is not a privilege order: `Edit` and `Manage` are incomparable.
/// Use [`AccessMode::within`] to compare privileges.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "lowercase")
)]
pub enum AccessMode {
    /// Read-only.
    View,
    /// Read and change data.
    Edit,
    /// Read and change schema and settings.
    Manage,
    /// Everything, including destructive and unclassified statements.
    Admin,
}

impl AccessMode {
    /// Every mode, in declaration order.
    pub const ALL: [AccessMode; 4] = [Self::View, Self::Edit, Self::Manage, Self::Admin];

    /// Whether this mode may run a statement of the given kind.
    #[must_use]
    pub fn permits(self, kind: StatementKind) -> bool {
        use StatementKind::{
            DataWrite, Destructive, Read, SchemaChange, TransactionControl, Unknown,
        };
        match kind {
            Read | TransactionControl => true,
            DataWrite => matches!(self, Self::Edit | Self::Admin),
            SchemaChange => matches!(self, Self::Manage | Self::Admin),
            Destructive | Unknown => self == Self::Admin,
        }
    }

    /// Whether everything this mode permits is also permitted by `ceiling`.
    #[must_use]
    pub fn within(self, ceiling: AccessMode) -> bool {
        const KINDS: [StatementKind; 6] = [
            StatementKind::Read,
            StatementKind::DataWrite,
            StatementKind::SchemaChange,
            StatementKind::Destructive,
            StatementKind::TransactionControl,
            StatementKind::Unknown,
        ];
        KINDS
            .iter()
            .all(|&k| !self.permits(k) || ceiling.permits(k))
    }
}

impl fmt::Display for AccessMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::View => "View",
            Self::Edit => "Edit",
            Self::Manage => "Manage",
            Self::Admin => "Admin",
        })
    }
}

impl FromStr for AccessMode {
    type Err = ParseModeError;

    /// Parses a mode name, ignoring case.
    ///
    /// # Errors
    ///
    /// Returns [`ParseModeError`] if `s` is not one of `view`, `edit`,
    /// `manage` or `admin`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|m| m.to_string().eq_ignore_ascii_case(s))
            .ok_or_else(|| ParseModeError::new(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_table_matches_spec() {
        use AccessMode::*;
        use StatementKind::*;
        let t = |m: AccessMode, k| m.permits(k);
        for m in AccessMode::ALL {
            assert!(t(m, Read));
            assert!(t(m, TransactionControl));
        }
        assert_eq!(
            [View, Edit, Manage, Admin].map(|m| t(m, DataWrite)),
            [false, true, false, true]
        );
        assert_eq!(
            [View, Edit, Manage, Admin].map(|m| t(m, SchemaChange)),
            [false, false, true, true]
        );
        assert_eq!(
            [View, Edit, Manage, Admin].map(|m| t(m, Destructive)),
            [false, false, false, true]
        );
        assert_eq!(
            [View, Edit, Manage, Admin].map(|m| t(m, Unknown)),
            [false, false, false, true]
        );
    }

    #[test]
    fn ceilings() {
        use AccessMode::*;
        assert!(View.within(View) && Edit.within(Admin) && Manage.within(Manage));
        assert!(
            !Edit.within(Manage)
                && !Manage.within(Edit)
                && !Admin.within(Edit)
                && !Edit.within(View)
        );
    }

    #[test]
    fn parse_and_display_round_trip() {
        for m in AccessMode::ALL {
            assert_eq!(m.to_string().parse::<AccessMode>().unwrap(), m);
        }
        assert_eq!("ADMIN".parse::<AccessMode>().unwrap(), AccessMode::Admin);
        let err = "root".parse::<AccessMode>().unwrap_err().to_string();
        assert!(err.contains("root") && err.contains("view"));
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_is_lowercase() {
        use serde::Deserialize;
        use serde::de::IntoDeserializer;
        use serde::de::value::Error;
        let de = IntoDeserializer::<Error>::into_deserializer("manage");
        assert_eq!(AccessMode::deserialize(de).unwrap(), AccessMode::Manage);
        let de = IntoDeserializer::<Error>::into_deserializer("Manage");
        assert!(AccessMode::deserialize(de).is_err());
    }
}
