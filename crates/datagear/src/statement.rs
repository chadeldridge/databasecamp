//! Statement classification kinds.

/// Declares [`StatementKind`] and builds [`StatementKind::ALL`] from the same
/// variant list, so a new variant can never be missing from `ALL`. Code that
/// iterates `ALL` (such as [`crate::AccessMode::within`]) relies on this to
/// fail closed.
macro_rules! statement_kinds {
    ($($(#[$meta:meta])* $variant:ident,)+) => {
        /// What a statement does, as determined by a dialect's classifier.
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub enum StatementKind {
            $($(#[$meta])* $variant,)+
        }

        impl StatementKind {
            /// Every kind, in declaration order.
            pub const ALL: [StatementKind; [$(stringify!($variant)),+].len()] =
                [$(Self::$variant),+];
        }
    };
}

statement_kinds! {
    /// Reads data without changing anything.
    Read,
    /// Inserts, updates or deletes data.
    DataWrite,
    /// Changes schema, settings, users or roles.
    SchemaChange,
    /// Drops or truncates objects.
    Destructive,
    /// Begins, commits or rolls back a transaction.
    TransactionControl,
    /// Could not be classified; fails closed and requires `Admin`.
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::StatementKind::{self, *};

    #[test]
    fn all_lists_every_variant_in_order() {
        let want = [
            Read,
            DataWrite,
            SchemaChange,
            Destructive,
            TransactionControl,
            Unknown,
        ];
        assert_eq!(StatementKind::ALL, want);
    }
}
