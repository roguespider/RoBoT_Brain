// src/database/migrations/split_diagnostics.rs
// Migration 30 — Split diagnostics table into metrics + health_reports tables
// per Architecture Appendix B Diagnostics Schema.
//
// Old schema: single `diagnostics` table with id, severity, category, message, file, line, created_at.
// New schema: metrics (performance metrics) + health_reports (health check results).
//
// Data migration:
// - diagnostics.severity -> health_reports.status (info->OK, warning->warning, error->error)
// - diagnostics.category -> health_reports.component
// - diagnostics.message -> health_reports.description

use anyhow::Result;
use rusqlite::Connection;

/// Create the metrics and health_reports tables, migrate data from the old
/// diagnostics table, and drop the diagnostics table.
pub fn run(conn: &Connection) -> Result<()> {
    // Create the metrics table (for performance metrics)
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS metrics (
            metric_id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            value REAL NOT NULL,
            unit TEXT,
            timestamp TEXT NOT NULL DEFAULT (datetime('now'))
        );

        CREATE INDEX IF NOT EXISTS idx_metric_name ON metrics(name);
        CREATE INDEX IF NOT EXISTS idx_metric_timestamp ON metrics(timestamp);
        ",
    )?;

    // Create the health_reports table (for health check results)
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS health_reports (
            report_id TEXT PRIMARY KEY,
            component TEXT NOT NULL,
            status TEXT NOT NULL,
            description TEXT NOT NULL,
            timestamp TEXT NOT NULL DEFAULT (datetime('now'))
        );

        CREATE INDEX IF NOT EXISTS idx_health_component ON health_reports(component);
        CREATE INDEX IF NOT EXISTS idx_health_status ON health_reports(status);
        CREATE INDEX IF NOT EXISTS idx_health_timestamp ON health_reports(timestamp);
        ",
    )?;

    // Migrate data from diagnostics to health_reports
    // Map severity levels to status values
    conn.execute_batch(
        "
        INSERT INTO health_reports (report_id, component, status, description, timestamp)
        SELECT
            id,
            category,
            CASE
                WHEN severity = 'info' THEN 'OK'
                WHEN severity = 'warning' THEN 'warning'
                WHEN severity = 'error' THEN 'error'
                WHEN severity = 'critical' THEN 'critical'
                ELSE 'unknown'
            END,
            message,
            created_at
        FROM diagnostics
        WHERE id NOT IN (SELECT report_id FROM health_reports);
        ",
    )?;

    tracing::debug!("Migrated diagnostics to health_reports");

    // Create the backup of the old table before dropping
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS diagnostics_backup AS
        SELECT * FROM diagnostics;
        ",
    )?;

    // Drop the old diagnostics table
    conn.execute_batch("DROP TABLE IF EXISTS diagnostics")?;

    tracing::info!("Migration 30: Split diagnostics into metrics + health_reports");

    Ok(())
}
