//! SQLite-backed persistence for the objective queue — construction, schema
//! bootstrap, enqueue/update/read/delete, bounded purging, and reload.
//!
//! Split out of the original `queue.rs` (LARGE_FILE_REFACTOR.md), following
//! the `cognitive_cycle/` and `loop_runner/` directory-module convention.

use crate::scheduler::cooboploop::queue::types::{AgentGoal, GoalStatus, ObjectiveQueue};
use crate::scheduler::cooboploop::sources::{ImprovementTarget, ObjectiveSource};
use rusqlite::Row;
use rusqlite::types::Value;

impl ObjectiveQueue {
    /// Hard cap on persisted goals so the objectives table cannot grow
    /// without bound across sessions.
    const MAX_PERSISTED_OBJECTIVES: usize = 5000;

    /// Create a new persistent queue backed by SQLite (§4 — survives cycles).
    /// Falls back to in-memory only if the database cannot be opened.
    pub fn new() -> Self {
        // Resolve the database beside the executable through the deployment
        // path manager (not the CWD). A bare relative path previously created
        // the database in the process working directory (e.g. project root
        // during cargo check), which is wrong: the DB must always live beside
        // the executable. The CWD-relative fallback only applies when the
        // executable path cannot be resolved at all.
        let db_path = crate::deployment::paths::PathManager::new()
            .map(|pm| pm.database_path())
            .unwrap_or_else(|e| {
                tracing::warn!(
                    "Could not resolve executable path for the objective queue database: {e}. Using CWD-relative fallback."
                );
                std::path::PathBuf::from(crate::deployment::paths::MAIN_DB_FILE_NAME)
            });
        match Self::open(&db_path.to_string_lossy()) {
            Ok(queue) => queue,
            Err(err) => {
                tracing::warn!(
                    "Failed to open persistent objective queue at {}. {}. Using in-memory fallback.",
                    db_path.display(),
                    err
                );
                Self {
                    goals: std::collections::HashMap::new(),
                    db: None,
                    terminal_transition_count: 0,
                }
            }
        }
    }

    /// Enqueue a goal — inserts into both in-memory map and SQLite.
    pub fn enqueue(&mut self, goal: &AgentGoal) -> Result<(), String> {
        // Dedup: skip re-enqueueing a title that already has a goal in a
        // non-terminal state (generators run every cycle).
        if self
            .goals
            .values()
            .any(|existing| existing.title == goal.title && !existing.status.is_terminal())
        {
            tracing::debug!(
                "Enqueue skipped: duplicate active goal '{}' (id {})",
                goal.title,
                goal.id
            );
            return Ok(());
        }
        // Bounded persistence: drop new goals with a warning once the cap
        // is reached instead of growing the table further.
        if self.goals.len() >= Self::MAX_PERSISTED_OBJECTIVES {
            tracing::warn!(
                "Objective queue at cap ({} goals); dropping new goal '{}'",
                self.goals.len(),
                goal.title
            );
            return Ok(());
        }
        // Serialize goal fields for SQLite
        let required_caps = serde_json::to_string(&goal.required_capabilities)
            .map_err(|e| format!("serialize required_capabilities: {e}"))?;
        let deps = serde_json::to_string(&goal.dependencies)
            .map_err(|e| format!("serialize dependencies: {e}"))?;
        let hist = serde_json::to_string(&goal.execution_history)
            .map_err(|e| format!("serialize execution_history: {e}"))?;
        let completion = goal.completion_state.clone().unwrap_or_default();
        let source_str = format!("{:?}", goal.source);
        let improvement_target_str = goal.improvement_target.as_ref().map(|t| format!("{:?}", t));
        let deadline = goal.deadline.map(|d| d.to_rfc3339());
        let estimated_cost = goal.estimated_cost.map(|c| c.to_string());
        let resource_reqs = serde_json::to_string(&goal.resource_requirements)
            .map_err(|e| format!("serialize resource_requirements: {e}"))?;

        // Insert into SQLite
        if let Some(ref conn) = self.db {
            // SQLite lacks ADD COLUMN IF NOT EXISTS, so probe the schema and
            // migrate older databases that predate the two columns.
            let existing_columns: Vec<String> = {
                let mut present = Vec::new();
                if let Ok(mut stmt) = conn.prepare("PRAGMA table_info(objectives)")
                    && let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(1))
                {
                    for name in rows.filter_map(Result::ok) {
                        present.push(name);
                    }
                }
                present
            };
            if !existing_columns.contains(&"estimated_cost".to_string())
                && let Err(e) =
                    conn.execute("ALTER TABLE objectives ADD COLUMN estimated_cost TEXT", [])
            {
                tracing::debug!("alter estimated_cost column: {e}");
            }
            if !existing_columns.contains(&"resource_requirements".to_string())
                && let Err(e) = conn.execute(
                    "ALTER TABLE objectives ADD COLUMN resource_requirements TEXT",
                    [],
                )
            {
                tracing::debug!("alter resource_requirements column: {e}");
            }
            if !existing_columns.contains(&"probability_of_success".to_string())
                && let Err(e) = conn.execute(
                    "ALTER TABLE objectives ADD COLUMN probability_of_success REAL DEFAULT 0.0",
                    [],
                )
            {
                tracing::debug!("alter probability_of_success column: {e}");
            }
            if !existing_columns.contains(&"improvement_target".to_string())
                && let Err(e) = conn.execute(
                    "ALTER TABLE objectives ADD COLUMN improvement_target TEXT",
                    [],
                )
            {
                tracing::debug!("alter improvement_target column: {e}");
            }

            conn.execute(
                "INSERT OR REPLACE INTO objectives (
                    id, title, description, priority, source, status,
                    deadline, expected_value, risk, learning_value,
                    required_capabilities, dependencies, execution_history,
                    completion_state, creation_timestamp, last_evaluation,
                    estimated_cost, resource_requirements, probability_of_success,
                    improvement_target
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
                rusqlite::params![
                    &goal.id,
                    &goal.title,
                    &goal.description,
                    goal.priority,
                    source_str,
                    format!("{:?}", goal.status),
                    deadline,
                    goal.expected_value,
                    goal.risk,
                    goal.learning_value,
                    required_caps,
                    deps,
                    hist,
                    completion,
                    goal.creation_timestamp
                        .map(|d| d.to_rfc3339())
                        .unwrap_or_default(),
                    goal.last_evaluation
                        .map(|d| d.to_rfc3339())
                        .unwrap_or_default(),
                    estimated_cost,
                    resource_reqs,
                    goal.probability_of_success,
                    improvement_target_str,
                ],
            )
            .map_err(|e| format!("INSERT objectives: {e}"))?;
        }

        self.goals.insert(goal.id.clone(), goal.clone());
        Ok(())
    }

    /// Enqueue multiple goals at once.
    pub fn enqueue_many(&mut self, goals: &[AgentGoal]) -> usize {
        let mut count = 0;
        for goal in goals {
            if self.enqueue(goal).is_ok() {
                count += 1;
            }
        }
        count
    }

    /// Get a goal by ID — checks in-memory first, then SQLite.
    pub fn get(&self, id: &str) -> Option<AgentGoal> {
        // Check in-memory first
        if let Some(goal) = self.goals.get(id) {
            return Some(goal.clone());
        }
        // Fall back to SQLite
        if let Some(ref conn) = self.db {
            let row = conn.query_row(
                "SELECT id, title, description, priority, source, status, deadline, expected_value, risk, learning_value, probability_of_success, required_capabilities, dependencies, execution_history, completion_state, creation_timestamp, last_evaluation, estimated_cost, resource_requirements, improvement_target FROM objectives WHERE id = ?1",
                [id],
                goal_from_row,
            ).ok();
            return row;
        }
        None
    }

    /// Update a goal — updates both in-memory and SQLite.
    pub fn update(&mut self, id: &str, goal: AgentGoal) -> Result<(), String> {
        let required_caps = serde_json::to_string(&goal.required_capabilities)
            .map_err(|e| format!("serialize required_capabilities: {e}"))?;
        let deps = serde_json::to_string(&goal.dependencies)
            .map_err(|e| format!("serialize dependencies: {e}"))?;
        let hist = serde_json::to_string(&goal.execution_history)
            .map_err(|e| format!("serialize execution_history: {e}"))?;
        let completion = goal.completion_state.clone().unwrap_or_default();
        let source_str = format!("{:?}", goal.source);
        let improvement_target_str = goal.improvement_target.as_ref().map(|t| format!("{:?}", t));
        let deadline = goal.deadline.map(|d| d.to_rfc3339());
        let resource_reqs = serde_json::to_string(&goal.resource_requirements)
            .map_err(|e| format!("serialize resource_requirements: {e}"))?;
        let estimated_cost = goal.estimated_cost.map(|c| c.to_string());

        if let Some(ref conn) = self.db {
            conn.execute(
                "UPDATE objectives SET title=?2, description=?3, priority=?4, source=?5, status=?6, deadline=?7, expected_value=?8, risk=?9, learning_value=?10, probability_of_success=?19, required_capabilities=?11, dependencies=?12, execution_history=?13, completion_state=?14, creation_timestamp=?15, last_evaluation=?16, estimated_cost=?17, resource_requirements=?18, improvement_target=?20 WHERE id=?1",
                rusqlite::params![
                    id, goal.title, goal.description, goal.priority, source_str,
                    format!("{:?}", goal.status), deadline, goal.expected_value, goal.risk,
                    goal.learning_value, required_caps, deps, hist, completion,
                    goal.creation_timestamp.map(|d| d.to_rfc3339()).unwrap_or_default(),
                    goal.last_evaluation.map(|d| d.to_rfc3339()).unwrap_or_default(),
                    estimated_cost, resource_reqs, goal.probability_of_success,
                    improvement_target_str,
                ],
            )
            .map_err(|e| format!("UPDATE objectives: {e}"))?;
        }

        self.goals.insert(id.to_string(), goal);
        Ok(())
    }

    /// Delete terminal-status goals from both SQLite and the in-memory map.
    /// Called each cycle after reload so the persistent queue stays bounded:
    /// generators re-enqueue new goals every cycle and terminal rows would
    /// otherwise accumulate without limit.
    ///
    /// Dependency-aware retention: `select_objective` resolves a goal's
    /// dependencies only against goals still present in the queue with status
    /// Completed, so purging a completed dependency would leave its dependents
    /// permanently Blocked; referenced terminal goals are therefore retained.
    pub fn purge_terminal(&mut self) -> Result<usize, String> {
        let referenced: std::collections::HashSet<String> = self
            .goals
            .values()
            .filter(|goal| !goal.status.is_terminal())
            .flat_map(|goal| goal.dependencies.iter().cloned())
            .collect();

        let mut removed = 0usize;
        let mut removed_ids: Vec<String> = Vec::new();

        self.goals.retain(|id, goal| {
            let terminal = goal.status.is_terminal();
            if terminal {
                if referenced.contains(id) {
                    tracing::debug!(
                        "Retaining terminal objective {id}: referenced as a dependency"
                    );
                    true
                } else {
                    tracing::debug!("Purging terminal objective {id}");
                    removed_ids.push(id.clone());
                    removed += 1;
                    false
                }
            } else {
                true
            }
        });

        if let Some(ref conn) = self.db {
            for id in &removed_ids {
                conn.execute(
                    "DELETE FROM objectives WHERE id = ?1",
                    rusqlite::params![id],
                )
                .map_err(|e| format!("DELETE terminal objective {id}: {e}"))?;
            }
        }

        if removed > 0 {
            tracing::info!("Purged {} terminal objectives from queue", removed);
        }

        Ok(removed)
    }

    /// Hard-delete a goal by id from both the in-memory map and SQLite.
    /// Returns true if a goal was removed, false if the id was not present.
    pub fn remove_goal(&mut self, id: &str) -> Result<bool, String> {
        let removed = self.goals.remove(id).is_some();
        if !removed {
            return Ok(removed);
        }
        if let Some(ref conn) = self.db {
            conn.execute(
                "DELETE FROM objectives WHERE id = ?1",
                rusqlite::params![id],
            )
            .map_err(|e| format!("DELETE objective {id}: {e}"))?;
        }
        Ok(removed)
    }

    /// Reload all goals from SQLite into memory (§4 — persistence continuity).
    pub fn reload(&mut self) -> Result<(), String> {
        if let Some(ref conn) = self.db {
            let mut stmt = conn
                .prepare("SELECT id, title, description, priority, source, status, deadline, expected_value, risk, learning_value, probability_of_success, required_capabilities, dependencies, execution_history, completion_state, creation_timestamp, last_evaluation, estimated_cost, resource_requirements, improvement_target FROM objectives")
                .map_err(|e| format!("prepare reload: {e}"))?;
            let rows = stmt
                .query_map([], goal_from_row)
                .map_err(|e| format!("query reload: {e}"))?;
            self.goals.clear();
            for goal_result in rows {
                let goal = goal_result.map_err(|e| format!("parse reload row: {e}"))?;
                self.goals.insert(goal.id.clone(), goal);
            }
        }
        Ok(())
    }

    /// Open a durable queue backed by SQLite at the given path.
    /// Creates the `objectives` table if it does not exist (schema from §A.4).
    pub fn open(path: &str) -> Result<Self, String> {
        let conn =
            rusqlite::Connection::open(path).map_err(|e| format!("open db {}: {}", path, e))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS objectives (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                description TEXT,
                priority REAL DEFAULT 0.0,
                source TEXT DEFAULT 'system',
                status TEXT DEFAULT 'DISCOVERED',
                deadline TEXT,
                expected_value REAL DEFAULT 0.0,
                risk REAL DEFAULT 0.5,
                learning_value REAL DEFAULT 0.0,
                required_capabilities TEXT,
                dependencies TEXT,
                execution_history TEXT,
                completion_state TEXT,
                created_at TEXT DEFAULT (datetime('now')),
                updated_at TEXT DEFAULT (datetime('now')),
                creation_timestamp TEXT,
                last_evaluation TEXT,
                estimated_cost REAL,
                resource_requirements TEXT DEFAULT '[]',
                probability_of_success REAL DEFAULT 0.0,
                improvement_target TEXT
            );",
        )
        .map_err(|e| format!("create objectives table: {}", e))?;
        Ok(Self {
            goals: std::collections::HashMap::new(),
            db: Some(conn),
            terminal_transition_count: 0,
        })
    }
}

/// Map a persisted `improvement_target` storage name back to its enum
/// variant (CoObOpLoop.md §3.5). The name is the `Debug` rendering stored
/// by enqueue/update; unrecognized names map to None, the same fallback
/// policy the source matchers apply to unknown values.
fn improvement_target_from_storage_name(name: &str) -> Option<ImprovementTarget> {
    match name {
        "ReasoningWorkflow" => Some(ImprovementTarget::ReasoningWorkflow),
        "Planning" => Some(ImprovementTarget::Planning),
        "ToolUsage" => Some(ImprovementTarget::ToolUsage),
        "MemoryRetrieval" => Some(ImprovementTarget::MemoryRetrieval),
        "MemoryOrganization" => Some(ImprovementTarget::MemoryOrganization),
        "ExecutionReliability" => Some(ImprovementTarget::ExecutionReliability),
        "Testing" => Some(ImprovementTarget::Testing),
        "HardwareUtilization" => Some(ImprovementTarget::HardwareUtilization),
        "InferencePerformance" => Some(ImprovementTarget::InferencePerformance),
        "SoftwareArchitecture" => Some(ImprovementTarget::SoftwareArchitecture),
        "ResourceUtilization" => Some(ImprovementTarget::ResourceUtilization),
        "ErrorDetection" => Some(ImprovementTarget::ErrorDetection),
        "RecoveryProcedure" => Some(ImprovementTarget::RecoveryProcedure),
        _ => None,
    }
}

/// Coerce any SQLite storage type to an optional f32. Numeric columns can
/// legitimately vary in storage type across schema generations: the live
/// database's `estimated_cost` column carries REAL affinity, so SQLite
/// coerces the current writer's TEXT binding back to Real, while older
/// binaries may have stored Integer or Text. Integer and Real convert
/// losslessly; Text is parsed (trimmed); NULL, blobs, and unparseable text
/// yield None — an honest "no value" that never drops the row.
fn value_to_f32(value: &Value) -> Option<f32> {
    match value {
        Value::Real(f) => Some(*f as f32),
        Value::Integer(i) => Some(*i as f32),
        Value::Text(s) => s.trim().parse::<f32>().ok(),
        Value::Null | Value::Blob(_) => None,
    }
}

/// Coerce any SQLite storage type to a String. Older schema generations may
/// have stored text columns as numeric values; formatting them keeps rows
/// loadable instead of failing the whole reload on a type mismatch.
fn value_to_string(value: &Value) -> String {
    match value {
        Value::Text(s) => s.clone(),
        Value::Integer(i) => i.to_string(),
        Value::Real(f) => f.to_string(),
        Value::Null => String::new(),
        Value::Blob(bytes) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Coerce any SQLite storage type to an optional UTC datetime. Text is parsed
/// as RFC 3339 (the format the current writer produces); generations that
/// stored epoch numbers (Integer/Real) convert via seconds-since-epoch.
/// NULL and blobs yield None.
fn value_to_utc_datetime(value: &Value) -> Option<chrono::DateTime<chrono::Utc>> {
    match value {
        Value::Text(s) => chrono::DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|dt| dt.with_timezone(&chrono::Utc)),
        Value::Integer(secs) => chrono::DateTime::from_timestamp_secs(*secs),
        Value::Real(secs) => chrono::DateTime::from_timestamp_secs(*secs as i64),
        Value::Null | Value::Blob(_) => None,
    }
}

/// Build an `AgentGoal` from one row of the objectives table. Shared by
/// `get()` and `reload()` so both read paths apply identical type-tolerant
/// conversion: a column whose SQLite storage type differs from the current
/// writer's is coerced honestly (see the `value_to_*` helpers) instead of
/// aborting the row and silently emptying the queue.
fn goal_from_row(row: &Row<'_>) -> rusqlite::Result<AgentGoal> {
    Ok(AgentGoal {
        id: row.get(0)?,
        title: row.get(1)?,
        description: row.get(2)?,
        priority: value_to_f32(&row.get::<_, Value>(3)?).unwrap_or(0.0),
        source: match row.get::<_, String>(4)?.as_str() {
            "HumanOrigin" => ObjectiveSource::HumanOrigin,
            "ExternalOpportunity" => ObjectiveSource::ExternalOpportunity,
            "SystemTrigger" => ObjectiveSource::SystemTrigger,
            "LearningTarget" => ObjectiveSource::LearningTarget,
            "ImprovementTarget" => ObjectiveSource::ImprovementTarget,
            "StrategicObjective" => ObjectiveSource::StrategicObjective,
            "Research" => ObjectiveSource::Research,
            "HardwareUtilization" => ObjectiveSource::HardwareUtilization,
            "InferencePerformance" => ObjectiveSource::InferencePerformance,
            "SoftwareArchitecture" => ObjectiveSource::SoftwareArchitecture,
            _ => ObjectiveSource::SystemTrigger,
        },
        improvement_target: improvement_target_from_storage_name(&value_to_string(
            &row.get::<_, Value>(19)?,
        )),
        status: match row.get::<_, String>(5)?.as_str() {
            "Discovered" => GoalStatus::Discovered,
            "Evaluating" => GoalStatus::Evaluating,
            "Accepted" => GoalStatus::Accepted,
            "Queued" => GoalStatus::Queued,
            "Blocked" => GoalStatus::Blocked,
            "Deferred" => GoalStatus::Deferred,
            "Active" => GoalStatus::Active,
            "Verifying" => GoalStatus::Verifying,
            "Completed" => GoalStatus::Completed,
            "Failed" => GoalStatus::Failed,
            "Cancelled" => GoalStatus::Cancelled,
            "Rejected" => GoalStatus::Rejected,
            "Archived" => GoalStatus::Archived,
            _ => GoalStatus::Discovered,
        },
        expected_value: value_to_f32(&row.get::<_, Value>(7)?).unwrap_or(0.0),
        risk: value_to_f32(&row.get::<_, Value>(8)?).unwrap_or(0.5),
        learning_value: value_to_f32(&row.get::<_, Value>(9)?).unwrap_or(0.0),
        probability_of_success: value_to_f32(&row.get::<_, Value>(10)?).unwrap_or(0.0),
        required_capabilities: serde_json::from_str(&row.get::<_, String>(11)?).unwrap_or_default(),
        dependencies: serde_json::from_str(&row.get::<_, String>(12)?).unwrap_or_default(),
        deadline: value_to_utc_datetime(&row.get::<_, Value>(6)?),
        execution_history: serde_json::from_str(&row.get::<_, String>(13)?).unwrap_or_default(),
        completion_state: match row.get::<_, Value>(14)? {
            Value::Null => None,
            other => Some(value_to_string(&other)),
        },
        creation_timestamp: value_to_utc_datetime(&row.get::<_, Value>(15)?),
        last_evaluation: value_to_utc_datetime(&row.get::<_, Value>(16)?),
        estimated_cost: value_to_f32(&row.get::<_, Value>(17)?),
        resource_requirements: serde_json::from_str(&row.get::<_, String>(18)?).unwrap_or_default(),
    })
}
