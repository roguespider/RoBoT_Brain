// src/database/migrations/planning_state.rs
// Migration 35 — planning_state table: durable PlanningState persistence.
//
// Spec (Planning chapter, "Planner State"): the planner state
// { active_goals, active_tasks, task_graph, constraints, assumptions, risks,
// priorities, selected_tools, selected_agents, checkpoints, progress } is
// "continuously updated and shared with the Execution Engine", and per the
// architecture design principle long-running objectives survive across
// sessions through persistent planning state.
//
// Singleton row (id = 1): one live planning state per database, replaced
// wholesale on every write (the state is a coherent snapshot, not a log).

use anyhow::Result;
use rusqlite::Connection;

/// Create the planning_state table.
pub fn run(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS planning_state (
            id          INTEGER PRIMARY KEY CHECK (id = 1),
            state_json  TEXT NOT NULL,
            updated_at  INTEGER NOT NULL
        );
        ",
    )?;
    Ok(())
}
