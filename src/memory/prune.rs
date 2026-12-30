//! Memory pruning policy - Per Architecture §17.5 "Memory lifecycle"
//!
//! Prunes low-value or aged memories from the active set.

use chrono::TimeZone;
use rusqlite::{Connection, Error};

/// Prune memories below importance threshold
pub fn prune_below_importance(conn: &Connection, threshold: f32) -> Result<usize, Error> {
    let deleted = conn.execute("DELETE FROM memories WHERE importance < ?1", [threshold])?;
    Ok(deleted)
}

/// Prune memories older than max_age_secs from now_ts.
///
/// The `created_at` column stores RFC 3339 TEXT (written by
/// `database::queries::memory::insert_memory` via `to_rfc3339()`), so the
/// cutoff is bound as an RFC 3339 string too: SQLite orders INTEGER values
/// before every TEXT value, so an integer-bound cutoff would compare false
/// against all rows and silently delete nothing. With both sides as RFC 3339
/// TEXT the comparison is lexicographic and therefore chronological.
pub fn prune_older_than(conn: &Connection, max_age_secs: u64, now_ts: i64) -> Result<usize, Error> {
    let cutoff_ts = now_ts.saturating_sub(max_age_secs as i64);
    let cutoff_dt = chrono::Utc.timestamp_opt(cutoff_ts, 0).single();
    let deleted = match cutoff_dt {
        Some(cutoff) => conn.execute(
            "DELETE FROM memories WHERE created_at < ?1",
            [cutoff.to_rfc3339()],
        )?,
        None => 0,
    };
    Ok(deleted)
}

/// Combined prune: delete by both importance and age thresholds
pub fn prune(
    conn: &Connection,
    importance_threshold: f32,
    max_age_secs: u64,
    now_ts: i64,
) -> Result<usize, Error> {
    let deleted_by_importance = prune_below_importance(conn, importance_threshold)?;
    let deleted_by_age = prune_older_than(conn, max_age_secs, now_ts)?;
    Ok(deleted_by_importance + deleted_by_age)
}
