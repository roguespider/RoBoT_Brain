// src/database/queries/diagnostics.rs
//! Query functions for the metrics and health_reports tables.
//!
//! Migrated from the legacy diagnostics table (migration 30).
//! The old diagnostics table was split into:
//! - metrics: performance metric records
//! - health_reports: health check results

use anyhow::Result;
use rusqlite::{Connection, params};

/// Insert a metric record.
pub fn insert_metric(
    conn: &Connection,
    metric_id: &str,
    name: &str,
    value: f64,
    unit: &str,
) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO metrics (metric_id, name, value, unit) \
         VALUES (?1, ?2, ?3, ?4)",
        params![metric_id, name, value, unit],
    )?;
    Ok(())
}

/// Insert a health report record.
pub fn insert_health_report(
    conn: &Connection,
    report_id: &str,
    component: &str,
    status: &str,
    description: &str,
) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO health_reports (report_id, component, status, description) \
         VALUES (?1, ?2, ?3, ?4)",
        params![report_id, component, status, description],
    )?;
    Ok(())
}

/// Query health reports by status.
pub fn query_health_reports_by_status(
    conn: &Connection,
    status: &str,
) -> Result<Vec<(String, String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT component, description, timestamp \
         FROM health_reports WHERE status = ?1 ORDER BY timestamp DESC",
    )?;
    let rows = stmt.query_map([status], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    let mut results = Vec::new();
    for row in rows {
        results.push(row?);
    }
    Ok(results)
}

/// Query all health reports.
pub fn list_health_reports(conn: &Connection) -> Result<Vec<(String, String, String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT component, status, description, timestamp \
         FROM health_reports ORDER BY timestamp DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })?;
    let mut results = Vec::new();
    for row in rows {
        results.push(row?);
    }
    Ok(results)
}

/// Count health reports by status.
pub fn count_health_reports_by_status(conn: &Connection) -> Result<Vec<(String, i64)>> {
    let mut stmt = conn.prepare("SELECT status, COUNT(*) FROM health_reports GROUP BY status")?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let mut results = Vec::new();
    for row in rows {
        results.push(row?);
    }
    Ok(results)
}

/// Query all metrics.
pub fn list_metrics(conn: &Connection) -> Result<Vec<(String, f64, String, String)>> {
    let mut stmt =
        conn.prepare("SELECT name, value, unit, timestamp FROM metrics ORDER BY timestamp DESC")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })?;
    let mut results = Vec::new();
    for row in rows {
        results.push(row?);
    }
    Ok(results)
}

/// Count metrics by name.
pub fn count_metrics_by_name(conn: &Connection) -> Result<Vec<(String, i64)>> {
    let mut stmt = conn.prepare("SELECT name, COUNT(*) FROM metrics GROUP BY name")?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let mut results = Vec::new();
    for row in rows {
        results.push(row?);
    }
    Ok(results)
}
