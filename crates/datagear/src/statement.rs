//! Statement classification kinds.

/// What a statement does, as determined by a dialect's classifier.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum StatementKind {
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
