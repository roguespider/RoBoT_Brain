// src/database/migrations/validation.rs
// Migration 019: Add Chapter 30 Testing and Validation Architecture tables (test_runs, test_results, benchmarks, failures, experiments, regressions).
//
// Per Architecture §30.26 Validation Database (RoBoT Architecture v0.0.2.md):
// testing history SHALL be stored in six tables:
// - test_runs: one record per test suite execution
// - test_results: individual test case outcomes within a run
// - benchmarks: category/metric measurements recorded over time
// - failures: recorded failures with resolution tracking
// - experiments: hypothesis-driven improvement experiments
// - regressions: metric degradations detected between runs
//
// This migration adds all six tables with supporting indexes.

use anyhow::Result;
use rusqlite::Connection;

/// Run all Chapter 30 Testing and Validation Architecture migrations.
pub fn run(conn: &Connection) -> Result<()> {
    migration_019_add_test_runs(conn)?;
    migration_019_add_test_results(conn)?;
    migration_019_add_benchmarks(conn)?;
    migration_019_add_failures(conn)?;
    migration_019_add_experiments(conn)?;
    migration_019_add_regressions(conn)?;
    Ok(())
}

/// Table: test_runs — one record per test suite execution.
fn migration_019_add_test_runs(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS test_runs (
            id TEXT PRIMARY KEY,
            suite TEXT NOT NULL,
            category TEXT NOT NULL DEFAULT 'general',
            trigger_source TEXT NOT NULL DEFAULT 'manual',
            status TEXT NOT NULL DEFAULT 'running',
            total INTEGER NOT NULL DEFAULT 0,
            passed INTEGER NOT NULL DEFAULT 0,
            failed INTEGER NOT NULL DEFAULT 0,
            duration_ms INTEGER,
            started_at TEXT NOT NULL DEFAULT (datetime('now')),
            finished_at TEXT,
            metadata TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_test_runs_suite ON test_runs(suite);
        CREATE INDEX IF NOT EXISTS idx_test_runs_category ON test_runs(category);
        CREATE INDEX IF NOT EXISTS idx_test_runs_status ON test_runs(status);
        CREATE INDEX IF NOT EXISTS idx_test_runs_started ON test_runs(started_at);
        ",
    )?;
    Ok(())
}

/// Table: test_results — individual test case outcomes within a run.
fn migration_019_add_test_results(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS test_results (
            id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES test_runs(id),
            test_name TEXT NOT NULL,
            category TEXT NOT NULL DEFAULT 'general',
            status TEXT NOT NULL,
            duration_ms INTEGER,
            error_message TEXT,
            details TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_test_results_run ON test_results(run_id);
        CREATE INDEX IF NOT EXISTS idx_test_results_status ON test_results(status);
        CREATE INDEX IF NOT EXISTS idx_test_results_name ON test_results(test_name);
        ",
    )?;
    Ok(())
}

/// Table: benchmarks — category/metric measurements recorded over time.
fn migration_019_add_benchmarks(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS benchmarks (
            id TEXT PRIMARY KEY,
            category TEXT NOT NULL,
            metric TEXT NOT NULL,
            value REAL NOT NULL,
            baseline REAL,
            delta_pct REAL,
            config TEXT,
            recorded_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_benchmarks_cat_metric ON benchmarks(category, metric);
        CREATE INDEX IF NOT EXISTS idx_benchmarks_recorded ON benchmarks(recorded_at);
        ",
    )?;
    Ok(())
}

/// Table: failures — recorded failures with resolution tracking.
fn migration_019_add_failures(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS failures (
            id TEXT PRIMARY KEY,
            category TEXT NOT NULL,
            subsystem TEXT NOT NULL,
            error_message TEXT NOT NULL,
            context TEXT,
            resolved INTEGER NOT NULL DEFAULT 0,
            resolved_at TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_failures_subsystem ON failures(subsystem);
        CREATE INDEX IF NOT EXISTS idx_failures_resolved ON failures(resolved);
        CREATE INDEX IF NOT EXISTS idx_failures_created ON failures(created_at);
        ",
    )?;
    Ok(())
}

/// Table: experiments — hypothesis-driven improvement experiments.
fn migration_019_add_experiments(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS experiments (
            id TEXT PRIMARY KEY,
            hypothesis TEXT NOT NULL,
            description TEXT,
            metric_before REAL,
            metric_after REAL,
            improvement_pct REAL,
            decision TEXT NOT NULL DEFAULT 'pending',
            started_at TEXT NOT NULL DEFAULT (datetime('now')),
            finished_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_experiments_decision ON experiments(decision);
        CREATE INDEX IF NOT EXISTS idx_experiments_started ON experiments(started_at);
        ",
    )?;
    Ok(())
}

/// Table: regressions — metric degradations detected between runs.
fn migration_019_add_regressions(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS regressions (
            id TEXT PRIMARY KEY,
            baseline_run_id TEXT,
            current_run_id TEXT,
            test_name TEXT NOT NULL,
            metric TEXT NOT NULL,
            baseline_value REAL,
            current_value REAL,
            delta_pct REAL,
            severity TEXT NOT NULL DEFAULT 'warning',
            resolved INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_regressions_test ON regressions(test_name);
        CREATE INDEX IF NOT EXISTS idx_regressions_severity ON regressions(severity);
        CREATE INDEX IF NOT EXISTS idx_regressions_resolved ON regressions(resolved);
        ",
    )?;
    Ok(())
}
