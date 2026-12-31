// src/database/migrations/mod.rs
// Database migrations module
// Migrations are split into versioned groups for easier maintenance:
// - v1: Core memory, decisions, and sources (migrations 001-003)
// - v2: Events, reputations, and scheduled tasks (migrations 004-006)
// - v3: Lineage, hypothesis engine, and memory graph (migrations 007-009)
// - v4: Hierarchical memory storage (migrations 010+)
// - convergence: Appendix B schema drift closure (migration 34,
//   schema_convergence: spec-domain tables, memory_nodes, legacy drops)
// - planning_state: durable PlanningState snapshot (migration 35)
// - objective_improvement_target: objectives.improvement_target column
//   (migration 36, CoObOpLoop.md §3.5 self-improvement taxonomy)

use std::time::Instant;

use anyhow::Result;
use rusqlite::Connection;

use crate::database::schema;
use crate::database::sqlite::SqliteDatabase;

pub mod advanced_features;
pub mod cognitive_observability;
pub mod configuration;
pub mod cooboploop;
pub mod cooboploop_schema;
pub mod core_data_storage;
pub mod experience_workflow_confidence;
pub mod hierarchical_memory;
pub mod job_queue;
pub mod knowledge_graph;
pub mod learning_patterns;
pub mod memory_contract;
pub mod new_subsystems_v16;
pub mod objective_improvement_target;
pub mod planning_state;
pub mod scheduling;
pub mod schema_convergence;
pub mod security;
pub mod split_ai_model;
pub mod split_architecture_trace;
pub mod split_conversation;
pub mod split_diagnostics;
pub mod split_execution;
pub mod split_planning;
pub mod split_tool;
pub mod subsystems_v18;
pub mod system_metadata;
pub mod tracking;
pub mod validation;
pub mod worker_coordination;

/// Run all pending migrations.
pub fn run(database: &SqliteDatabase) -> Result<()> {
    let conn = database.connection()?;

    run_migrations(&conn)?;

    // Appendix B schema contract check: log any core table the migration
    // sequence failed to produce. An empty missing list means the live
    // schema matches the spec's Appendix B core table set.
    let missing_tables = schema::verify_core_schema(&conn)?;
    if missing_tables.is_empty() {
        tracing::info!(
            schema_version = schema::SCHEMA_VERSION,
            core_table_count = schema::CORE_TABLES.len(),
            "Appendix B core schema verified"
        );
    } else {
        tracing::warn!(
            schema_version = schema::SCHEMA_VERSION,
            missing_tables = ?missing_tables,
            "Appendix B core schema verification found missing tables"
        );
    }

    Ok(())
}

/// Execute migration sequence.
///
/// Each version arm runs as one atomic unit: the arm's DDL and its
/// `schema_version` bump commit together (BEGIN ... COMMIT), and any error
/// rolls the arm back (ROLLBACK), leaving the database at the previous
/// version so the next startup retries cleanly. Every arm is traced (start,
/// outcome, duration) under target "database". After the whole sequence
/// succeeds, `PRAGMA integrity_check` verifies the result. Errors propagate
/// unchanged: startup remains fail-fast.
fn run_migrations(conn: &Connection) -> Result<()> {
    create_migration_table(conn)?;

    let mut version = current_version(conn)?;

    // Run all pending migrations sequentially
    while version < 36 {
        let next = match version {
            0..=2 => {
                run_transactional_arm(conn, version, 3, core_data_storage::run)?;
                3
            }
            3..=5 => {
                run_transactional_arm(conn, version, 6, |c| {
                    tracking::run(c)?;
                    scheduling::run(c)
                })?;
                6
            }
            6..=8 => {
                run_transactional_arm(conn, version, 9, advanced_features::run)?;
                9
            }
            9 | 10 => {
                run_transactional_arm(conn, version, 11, hierarchical_memory::run)?;
                11
            }
            11 => {
                run_transactional_arm(conn, version, 12, job_queue::run)?;
                12
            }
            12 => {
                run_transactional_arm(conn, version, 13, cooboploop::run)?;
                13
            }
            13 => {
                run_transactional_arm(conn, version, 14, knowledge_graph::run)?;
                14
            }
            14 => {
                run_transactional_arm(conn, version, 15, experience_workflow_confidence::run)?;
                15
            }
            15 => {
                // new_subsystems_v16::run reports rusqlite::Error; convert
                // it to anyhow so every arm shares one error type.
                run_transactional_arm(conn, version, 16, |c| {
                    new_subsystems_v16::run(c).map_err(anyhow::Error::from)
                })?;
                16
            }
            16 => {
                run_transactional_arm(conn, version, 17, memory_contract::run)?;
                17
            }
            17 => {
                run_transactional_arm(conn, version, 18, subsystems_v18::run)?;
                18
            }
            18 => {
                run_transactional_arm(conn, version, 19, security::run)?;
                19
            }
            19 => {
                run_transactional_arm(conn, version, 20, cognitive_observability::run)?;
                20
            }
            20 => {
                run_transactional_arm(conn, version, 21, worker_coordination::run)?;
                21
            }
            21 => {
                run_transactional_arm(conn, version, 22, system_metadata::run)?;
                22
            }
            22 => {
                run_transactional_arm(conn, version, 23, configuration::run)?;
                23
            }
            23 => {
                run_transactional_arm(conn, version, 24, split_conversation::run)?;
                24
            }
            24 => {
                run_transactional_arm(conn, version, 25, split_planning::run)?;
                25
            }
            25 => {
                run_transactional_arm(conn, version, 26, split_execution::run)?;
                26
            }
            26 => {
                run_transactional_arm(conn, version, 27, split_ai_model::run)?;
                27
            }
            27 => {
                run_transactional_arm(conn, version, 28, split_tool::run)?;
                28
            }
            28 => {
                run_transactional_arm(conn, version, 29, split_architecture_trace::run)?;
                29
            }
            29 => {
                run_transactional_arm(conn, version, 30, split_diagnostics::run)?;
                30
            }
            30 => {
                run_transactional_arm(conn, version, 31, learning_patterns::run)?;
                31
            }
            31 => {
                run_transactional_arm(conn, version, 32, validation::run)?;
                32
            }
            32 => {
                run_transactional_arm(conn, version, 33, cooboploop_schema::run)?;
                33
            }
            33 => {
                // schema_convergence::run opens its own transaction via
                // with_transaction; SQLite rejects a nested BEGIN, so the
                // runner must not wrap this arm in a second transaction.
                run_module_transactional_arm(conn, version, 34, schema_convergence::run)?;
                34
            }
            34 => {
                run_transactional_arm(conn, version, 35, planning_state::run)?;
                35
            }
            35 => {
                // objective_improvement_target::run opens its own
                // transaction via with_transaction (see arm 33).
                run_module_transactional_arm(conn, version, 36, objective_improvement_target::run)?;
                36
            }
            _ => break,
        };
        version = next;
    }

    verify_database_integrity(conn)?;

    Ok(())
}

/// Run one migration arm inside an explicit SQLite transaction.
///
/// The arm's DDL and its `schema_version` bump are one atomic unit:
/// COMMIT on success, ROLLBACK on error. The failure is logged under
/// target "database" and the error propagates, so startup remains
/// fail-fast and the database stays at the previous version for the
/// next startup to retry.
fn run_transactional_arm(
    conn: &Connection,
    from: i32,
    to: i32,
    step: impl FnOnce(&Connection) -> Result<()>,
) -> Result<()> {
    let started = Instant::now();
    tracing::info!(
        target: "database",
        from_version = from,
        to_version = to,
        "migration arm starting"
    );

    conn.execute_batch("BEGIN")?;
    let outcome = step(conn).and_then(|()| set_version(conn, to));
    match outcome {
        Ok(()) => {
            conn.execute_batch("COMMIT")?;
            tracing::info!(
                target: "database",
                from_version = from,
                to_version = to,
                duration_ms = started.elapsed().as_millis() as u64,
                outcome = "success",
                "migration arm completed"
            );
            Ok(())
        }
        Err(e) => {
            tracing::error!(
                target: "database",
                from_version = from,
                to_version = to,
                duration_ms = started.elapsed().as_millis() as u64,
                outcome = "failure",
                error = %e,
                "migration arm failed; transaction rolled back"
            );
            conn.execute_batch("ROLLBACK")?;
            Err(e)
        }
    }
}

/// Run one migration arm whose module opens its own transaction.
///
/// [`schema_convergence::run`] and [`objective_improvement_target::run`]
/// wrap their DDL in [`crate::database::transactions::with_transaction`];
/// SQLite rejects a nested BEGIN ("cannot start a transaction within a
/// transaction"), so the runner must not add a second transaction around
/// them. This variant provides the same per-version tracing and the same
/// fail-fast semantics: the module's transaction rolls back its own DDL
/// on error, the failure is logged, and the error propagates. The
/// `schema_version` bump only runs after the module succeeded, so a
/// failed arm leaves the version at its previous value.
fn run_module_transactional_arm(
    conn: &Connection,
    from: i32,
    to: i32,
    step: impl FnOnce(&Connection) -> Result<()>,
) -> Result<()> {
    let started = Instant::now();
    tracing::info!(
        target: "database",
        from_version = from,
        to_version = to,
        "migration arm starting"
    );

    let outcome = step(conn).and_then(|()| set_version(conn, to));
    match outcome {
        Ok(()) => {
            tracing::info!(
                target: "database",
                from_version = from,
                to_version = to,
                duration_ms = started.elapsed().as_millis() as u64,
                outcome = "success",
                "migration arm completed"
            );
            Ok(())
        }
        Err(e) => {
            tracing::error!(
                target: "database",
                from_version = from,
                to_version = to,
                duration_ms = started.elapsed().as_millis() as u64,
                outcome = "failure",
                error = %e,
                "migration arm failed; module transaction rolled back"
            );
            Err(e)
        }
    }
}

/// Verify the migrated database with `PRAGMA integrity_check`.
///
/// Mirrors `MaintenanceWorker::task_integrity_check`
/// (src/workers/maintenance_worker.rs): a non-ok report is logged and
/// propagated as an error, matching this module's fail-fast style.
fn verify_database_integrity(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare("PRAGMA integrity_check")?;
    let report: String = stmt.query_row([], |row| row.get(0))?;
    if report == "ok" {
        tracing::info!(
            target: "database",
            "post-migration PRAGMA integrity_check: ok"
        );
        Ok(())
    } else {
        tracing::error!(
            target: "database",
            report = %report,
            "post-migration PRAGMA integrity_check reported corruption"
        );
        Err(anyhow::anyhow!("PRAGMA integrity_check reported: {report}"))
    }
}

// ==========================================================
// Migration tracking
// ==================================================

fn create_migration_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS schema_version (

            version INTEGER NOT NULL

        );

        INSERT INTO schema_version(version)

        SELECT 0

        WHERE NOT EXISTS
        (
            SELECT 1 FROM schema_version
        );
        ",
    )?;

    Ok(())
}

fn current_version(conn: &Connection) -> Result<i32> {
    let version = conn.query_row("SELECT version FROM schema_version", [], |row| row.get(0))?;

    Ok(version)
}

fn set_version(conn: &Connection, version: i32) -> Result<()> {
    conn.execute("UPDATE schema_version SET version=?1", [version])?;

    Ok(())
}
