//! Database schema contract — per Architecture §21 / §22 and Appendix B.
//!
//! Appendix B ("Database Schemas") defines the logical table set the database
//! must hold. The physical table names created by the migrations follow
//! Appendix B with two conventions: the migration tracking table is singular
//! (`schema_version`), and the experience-domain tables kept their singular
//! physical names (`experience`, `skill`, `lesson`, `workflow_schema`).
//! [`CORE_TABLES`] lists the live physical names; [`verify_core_schema`]
//! checks them against the live database at the end of every migration run
//! (live caller: `crate::database::migrations::run`).

use rusqlite::Connection;

/// Schema version for the robot brain database.
pub const SCHEMA_VERSION: &str = "v0.0.2.1";

/// Appendix B core tables, using the live physical names created by the
/// migrations (see the module docs for the singular/plural conventions).
pub const CORE_TABLES: &[&str] = &[
    // Core
    "system_metadata",
    "schema_version",
    "configuration",
    // Memory
    "memories",
    "memory_embeddings",
    "memory_relationships",
    // Knowledge
    "knowledge_nodes",
    "knowledge_edges",
    // Experience
    "experience",
    "skill",
    "lesson",
    "workflow_schema",
    // Learning
    "hypotheses",
    "confidence_history",
    // Conversation
    "conversations",
    "messages",
    // Planning
    "goals",
    "plans",
    "tasks",
    // Execution
    "executions",
    "execution_steps",
    // Models
    "ai_models",
    "model_usage",
    // Tools
    "tools",
    "tool_calls",
    // Tracing
    "architecture_traces",
    "trace_events",
    // Diagnostics
    "metrics",
    "health_reports",
];

/// Verify that every [`CORE_TABLES`] entry exists in the live database.
///
/// Returns the missing table names in [`CORE_TABLES`] order; an empty vector
/// means the schema matches Appendix B. Called by the migration runner after
/// the migration sequence completes (live caller:
/// `crate::database::migrations::run`).
pub fn verify_core_schema(conn: &Connection) -> Result<Vec<String>, rusqlite::Error> {
    let mut present: std::collections::HashSet<String> = std::collections::HashSet::new();
    {
        let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        for name in rows {
            let present_name: String = name?;
            present.insert(present_name);
        }
    }
    let mut missing: Vec<String> = Vec::new();
    for table in CORE_TABLES {
        if !present.contains(*table) {
            missing.push((*table).to_string());
        }
    }
    Ok(missing)
}
