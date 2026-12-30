//! Learning confidence updates - Per Architecture §10.5 "Confidence updates"

use rusqlite::Connection;

/// Decay confidence over time.
///
/// Per Architecture §10.5: confidence decays based on time since last update.
/// Retrieves current confidence from storage, applies exponential decay formula.
///
/// Decay formula: `current * 0.5^(hours * decay_rate)`
/// This halves confidence for each decay_rate hour period.
///
/// Live caller: `task_confidence_maintenance` in
/// `src/workers/maintenance_worker.rs` (scheduled ConfidenceMaintenance
/// maintenance task).
pub fn decay_confidence(
    conn: &Connection,
    item_id: &str,
    hours_since_update: f64,
    decay_rate: f32,
) -> f32 {
    let item_context = item_id.to_string();
    tracing::debug!(
        item_id = %item_context,
        hours_since_update = hours_since_update,
        decay_rate = decay_rate,
        "Decaying confidence for item"
    );

    // Retrieve current confidence from storage
    let current = retrieve_current_confidence(conn, &item_context);

    // Apply exponential decay: confidence halves for each decay_rate hour
    let decayed = current * (0.5_f32).powf((hours_since_update as f32) * decay_rate);

    // Clamp to valid range [0.0, 1.0]
    decayed.clamp(0.0, 1.0)
}

/// Retrieve the current confidence for a learned item from storage.
///
/// Queries the confidence_history table for the most recent confidence value
/// for the given item_id. Returns 0.5 as default if no history exists.
fn retrieve_current_confidence(conn: &Connection, item_id: &str) -> f32 {
    // Query the most recent confidence value from confidence_history
    match conn.query_row(
        "SELECT new_confidence FROM confidence_history \
         WHERE item_id = ?1 \
         ORDER BY timestamp DESC \
         LIMIT 1",
        [item_id],
        |row| row.get::<_, f64>(0),
    ) {
        Ok(confidence) => confidence as f32,
        Err(_) => {
            // No history found — use default confidence
            tracing::debug!(item_id = %item_id, "No confidence history found, using default 0.5");
            0.5
        }
    }
}

/// Get stale learned items from the confidence history.
///
/// Per Architecture §10.5: retrieves items with low confidence or high age.
///
/// An item is stale when its most recent persisted confidence (the latest
/// `confidence_history` row for that `item_id`) is below `min_confidence`
/// AND its age since that last update exceeds `max_age_hours`. Returns each
/// stale item paired with its age in hours, so callers can feed the age
/// directly into [`decay_confidence`] for time-based decay.
///
/// Live caller: `task_confidence_maintenance` in
/// `src/workers/maintenance_worker.rs` (scheduled ConfidenceMaintenance
/// maintenance task).
pub fn get_stale_items(
    conn: &rusqlite::Connection,
    min_confidence: f32,
    max_age_hours: u64,
) -> Result<Vec<(String, f64)>, rusqlite::Error> {
    // One row per item: the latest persisted confidence wins (highest rowid
    // breaks timestamp ties), filtered by the confidence floor and the age.
    let max_age_i64 = i64::try_from(max_age_hours).unwrap_or(i64::MAX);
    let mut stmt = conn.prepare(
        "SELECT ch.item_id, (julianday('now') - julianday(ch.timestamp)) * 24.0 \
         FROM confidence_history ch \
         WHERE ch.rowid IN (SELECT MAX(rowid) FROM confidence_history GROUP BY item_id) \
           AND ch.new_confidence < ?1 \
           AND (julianday('now') - julianday(ch.timestamp)) * 24.0 > ?2",
    )?;
    let results: Vec<(String, f64)> = stmt
        .query_map(rusqlite::params![min_confidence, max_age_i64], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .filter_map(Result::ok)
        .collect();
    Ok(results)
}

/// Update confidence for a learned item, persisting the change so future
/// reads see it.
///
/// Persists through the `confidence_history` table (migration 017): the
/// previous value is read via [`retrieve_current_confidence`] and the new
/// value is appended, so [`decay_confidence`] (which reads the latest
/// persisted value) reflects this update. Returns
/// [`crate::learning::types::LearningError::UpdateFailed`] when the write
/// fails - never a silent no-op.
///
/// Live caller: `task_confidence_maintenance` in
/// `src/workers/maintenance_worker.rs` (scheduled ConfidenceMaintenance
/// maintenance task).
pub fn update_confidence(
    conn: &rusqlite::Connection,
    item_id: &str,
    new_confidence: f32,
) -> Result<(), crate::learning::types::LearningError> {
    let clamped = new_confidence.clamp(0.0, 1.0);
    let old_confidence = retrieve_current_confidence(conn, item_id) as f64;
    let record_id = uuid::Uuid::new_v4().to_string();
    crate::database::queries::confidence_history::insert_confidence_history(
        conn,
        &record_id,
        item_id,
        old_confidence,
        clamped as f64,
        "learning::confidence::update_confidence",
    )
    .map_err(|e| crate::learning::types::LearningError::UpdateFailed(e.to_string()))?;
    tracing::debug!(
        item_id = %item_id,
        old_confidence = old_confidence,
        new_confidence = clamped,
        "Confidence updated and persisted to confidence_history"
    );
    Ok(())
}
