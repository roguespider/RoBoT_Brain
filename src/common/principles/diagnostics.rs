//! Diagnostics persistence — records diagnostic events from the architecture
//! enforcement system (Chapter 24).
//!
//! Writes to the health_reports table (migrated from the legacy diagnostics
//! table in migration 30).

use anyhow::Result;
use std::sync::Arc;

use crate::database::queries::diagnostics::insert_health_report;
use crate::database::sqlite::SqliteDatabase;

/// Map severity levels to health report status values.
fn map_severity_to_status(severity: &str) -> &'static str {
    match severity {
        "info" => "OK",
        "warning" => "warning",
        "error" => "error",
        "critical" => "critical",
        _ => "unknown",
    }
}

/// Record a diagnostic event from the architecture enforcement gate.
///
/// Called whenever the architecture acceptance gate produces a decision
/// (accept or reject).  The severity is `INFO` for accepted contributions
/// and `WARN` for rejected ones.
pub async fn record_diagnostic(
    db: &Arc<SqliteDatabase>,
    severity: &str,
    category: &str,
    message: &str,
) -> Result<()> {
    let id = uuid::Uuid::new_v4().to_string();
    let status = map_severity_to_status(severity);
    let conn = db.connection()?;
    insert_health_report(&conn, &id, category, status, message)?;
    tracing::debug!(
        diagnostic_id = id,
        severity,
        category,
        "Diagnostic recorded"
    );
    Ok(())
}
