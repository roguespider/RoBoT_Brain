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
fn run_migrations(conn: &Connection) -> Result<()> {
    create_migration_table(conn)?;

    let mut version = current_version(conn)?;

    // Run all pending migrations sequentially
    while version < 36 {
        match version {
            0..=2 => {
                core_data_storage::run(conn)?;
                version = 3;
            }
            3..=5 => {
                tracking::run(conn)?;
                scheduling::run(conn)?;
                version = 6;
            }
            6..=8 => {
                advanced_features::run(conn)?;
                version = 9;
            }
            9 | 10 => {
                hierarchical_memory::run(conn)?;
                version = 11;
            }
            11 => {
                job_queue::run(conn)?;
                version = 12;
            }
            12 => {
                cooboploop::run(conn)?;
                version = 13;
            }
            13 => {
                knowledge_graph::run(conn)?;
                version = 14;
            }
            14 => {
                experience_workflow_confidence::run(conn)?;
                version = 15;
            }
            15 => {
                new_subsystems_v16::run(conn)?;
                version = 16;
            }
            16 => {
                memory_contract::run(conn)?;
                version = 17;
            }
            17 => {
                subsystems_v18::run(conn)?;
                version = 18;
            }
            18 => {
                security::run(conn)?;
                version = 19;
            }
            19 => {
                cognitive_observability::run(conn)?;
                version = 20;
            }
            20 => {
                worker_coordination::run(conn)?;
                version = 21;
            }
            21 => {
                system_metadata::run(conn)?;
                version = 22;
            }
            22 => {
                configuration::run(conn)?;
                version = 23;
            }
            23 => {
                split_conversation::run(conn)?;
                version = 24;
            }
            24 => {
                split_planning::run(conn)?;
                version = 25;
            }
            25 => {
                split_execution::run(conn)?;
                version = 26;
            }
            26 => {
                split_ai_model::run(conn)?;
                version = 27;
            }
            27 => {
                split_tool::run(conn)?;
                version = 28;
            }
            28 => {
                split_architecture_trace::run(conn)?;
                version = 29;
            }
            29 => {
                split_diagnostics::run(conn)?;
                version = 30;
            }
            30 => {
                learning_patterns::run(conn)?;
                version = 31;
            }
            31 => {
                validation::run(conn)?;
                version = 32;
            }
            32 => {
                cooboploop_schema::run(conn)?;
                version = 33;
            }
            33 => {
                schema_convergence::run(conn)?;
                version = 34;
            }
            34 => {
                planning_state::run(conn)?;
                version = 35;
            }
            35 => {
                objective_improvement_target::run(conn)?;
                version = 36;
            }
            _ => break,
        }
        set_version(conn, version)?;
    }

    Ok(())
}

// ==========================================================
// Migration tracking
// ==========================================================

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
