// src/database/migrations/split_planning.rs
// Migration 25 — Split planning table into goals + plans + tasks tables
// per Architecture Appendix B Planning Schema.
//
// Old schema: single `planning` table with id, plan_id, goal, status, confidence.
// New schema: goals (intentions) + plans (strategies) + tasks (action items).

use anyhow::Result;
use rusqlite::Connection;

/// Create the goals, plans, and tasks tables, and migrate data from the old
/// planning table if it exists.
pub fn run(conn: &Connection) -> Result<()> {
    // Create the goals table (future intentions).
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS goals (
            id               TEXT PRIMARY KEY NOT NULL,
            description      TEXT NOT NULL DEFAULT '',
            priority         INTEGER NOT NULL DEFAULT 0,
            status           TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending', 'active', 'completed', 'cancelled')),
            confidence       REAL NOT NULL DEFAULT 0.5,
            created_at       INTEGER NOT NULL,
            completed_at     INTEGER
        );

        CREATE INDEX IF NOT EXISTS idx_goals_status ON goals(status);
        CREATE INDEX IF NOT EXISTS idx_goals_priority ON goals(priority);
        ",
    )?;

    // Create the plans table (strategies for achieving goals).
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS plans (
            id                   TEXT PRIMARY KEY NOT NULL,
            goal_id              TEXT NOT NULL REFERENCES goals(id),
            strategy             TEXT NOT NULL DEFAULT '',
            estimated_complexity INTEGER NOT NULL DEFAULT 0,
            success_prediction   REAL NOT NULL DEFAULT 0.0,
            created_at           INTEGER NOT NULL,
            updated_at           INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_plans_goal ON plans(goal_id);
        ",
    )?;

    // Create the tasks table (action items within plans).
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS tasks (
            id          TEXT PRIMARY KEY NOT NULL,
            plan_id     TEXT NOT NULL REFERENCES plans(id),
            description TEXT NOT NULL DEFAULT '',
            `order`     INTEGER NOT NULL DEFAULT 0,
            status      TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending', 'active', 'completed', 'failed')),
            dependencies TEXT NOT NULL DEFAULT '[]',
            result      TEXT NOT NULL DEFAULT '',
            created_at  INTEGER NOT NULL,
            updated_at  INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_tasks_plan ON tasks(plan_id);
        CREATE INDEX IF NOT EXISTS idx_tasks_status ON tasks(status);
        ",
    )?;

    // Migrate data from old planning table if it exists.
    migrate_data(conn)?;

    Ok(())
}

/// Migrate rows from the legacy `planning` table into the new schema.
fn migrate_data(conn: &Connection) -> Result<()> {
    // Check if old table exists.
    let old_exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='planning'",
        [],
        |row| row.get(0),
    )?;

    if old_exists == 0 {
        return Ok(());
    }

    // Extract old rows.
    let mut stmt =
        conn.prepare("SELECT plan_id, goal, status, confidence, created_at FROM planning")?;

    let rows = stmt.query_map([], |row| {
        let plan_id: String = row.get(0)?;
        let goal: String = row.get(1)?;
        let status: String = row.get(2)?;
        let confidence: f64 = row.get(3)?;
        let created_at: String = row.get(4)?;
        Ok((plan_id, goal, status, confidence, created_at))
    })?;

    for row in rows.flatten() {
        let (plan_id, goal, status, confidence, created_at) = row;

        // Insert the goal record.
        let goal_id = uuid::Uuid::new_v4().to_string();
        conn.execute(
            "INSERT OR IGNORE INTO goals (id, description, priority, status, confidence, created_at)
             VALUES (?1, ?2, 0, ?3, ?4, ?5)",
            rusqlite::params![&goal_id, &goal, &status, &confidence, &created_at],
        )?;

        // Insert the plan record.
        let plan_id_new = uuid::Uuid::new_v4().to_string();
        conn.execute(
            "INSERT OR IGNORE INTO plans (id, goal_id, strategy, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            rusqlite::params![&plan_id_new, &goal_id, &plan_id, &created_at],
        )?;

        // Insert the task record.
        let task_id = uuid::Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO tasks (id, plan_id, description, `order`, status, created_at, updated_at)
             VALUES (?1, ?2, ?3, 0, ?4, ?5, ?5)",
            rusqlite::params![&task_id, &plan_id_new, &goal, &status, &created_at],
        )?;
    }

    Ok(())
}
