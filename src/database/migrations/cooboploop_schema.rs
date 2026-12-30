// src/database/migrations/cooboploop_schema.rs
// Migration 032: CoObOpLoop hardware snapshot schema alignment.
//
// Migration 012 (cooboploop.rs) created `hardware_snapshots` with 12 columns,
// but HardwareRegistry::update (src/scheduler/cooboploop/hardware/mod.rs)
// persists the full HardwareProfile: supported_runtimes, accelerators,
// connected_devices, current_utilization_percent, available_compute_units,
// thermal_state_detail, resource_state_summary, and timestamp are absent from
// the table, so the INSERT fails prepare ("no such column") on every cycle.
// The table therefore stays empty and starves the DegradedPerformance,
// hardware-utilization, and resource-utilization readers (CoObOpLoop.md §3.3).
// This migration adds the missing columns; run_migrations is gated by
// schema_version so each ALTER executes exactly once per database.

use anyhow::Result;
use rusqlite::Connection;

pub fn run(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "ALTER TABLE hardware_snapshots ADD COLUMN supported_runtimes TEXT;
         ALTER TABLE hardware_snapshots ADD COLUMN accelerators TEXT;
         ALTER TABLE hardware_snapshots ADD COLUMN connected_devices TEXT;
         ALTER TABLE hardware_snapshots ADD COLUMN current_utilization_percent REAL;
         ALTER TABLE hardware_snapshots ADD COLUMN available_compute_units REAL;
         ALTER TABLE hardware_snapshots ADD COLUMN thermal_state_detail TEXT;
         ALTER TABLE hardware_snapshots ADD COLUMN resource_state_summary TEXT;
         ALTER TABLE hardware_snapshots ADD COLUMN timestamp TEXT;
         CREATE UNIQUE INDEX IF NOT EXISTS idx_inspection_issues_dedup
             ON inspection_issues(target, severity, description);",
    )?;
    Ok(())
}
