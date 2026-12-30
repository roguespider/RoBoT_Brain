//! Database transactions — per Architecture Chapter 21 (Storage Architecture).
//!
//! Provides transaction isolation and rollback for multi-step DB operations.
//! [`with_transaction`] opens a real SQLite transaction: the closure receives
//! the [`rusqlite::Transaction`] guard and performs every write through it.
//! The transaction commits when the closure returns `Ok` and rolls back when
//! it returns `Err` (the guard drops without committing).

use anyhow::Result;
use rusqlite::Connection;

/// Execute a function within a real database transaction.
///
/// The closure receives the open transaction and performs all writes through
/// it. When the closure returns `Ok(value)`, the transaction commits and
/// `value` is returned; when it returns `Err`, the transaction is rolled back
/// (the guard drops uncommitted) and the error propagates to the caller.
///
/// The connection is borrowed immutably, so this uses
/// [`Connection::unchecked_transaction`]: SQLite rejects nesting with a
/// runtime error rather than a compile-time `&mut` requirement. Callers must
/// not hold an open transaction on the connection while calling this.
///
/// Live caller: [`crate::database::migrations::schema_convergence::run`].
pub fn with_transaction<R>(
    conn: &Connection,
    f: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<R>,
) -> Result<R> {
    let tx = conn.unchecked_transaction()?;
    let value = f(&tx)?;
    tx.commit()?;
    Ok(value)
}
