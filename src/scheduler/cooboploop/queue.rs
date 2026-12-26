// /src/CoObOpLoop/queue.rs
// Objective queue management for the CoObOpLoop system.
// Will be populated incrementally per §4.

use super::sources::ObjectiveSource;

/// Status of a goal in the queue.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum GoalStatus {
    /// Goal discovered but not yet evaluated.
    Discovered,

    /// Goal is being evaluated.
    Evaluating,

    /// Goal accepted and queued for execution.
    Accepted,

    /// Goal queued for execution.
    Queued,

    /// Goal blocked by dependencies.
    Blocked,

    /// Goal deferred to later.
    Deferred,

    /// Goal is actively being executed.
    Active,

    /// Goal is being verified.
    Verifying,

    /// Goal completed successfully.
    Completed,

    /// Goal failed.
    Failed,

    /// Goal cancelled.
    Cancelled,

    /// Goal rejected.
    Rejected,

    /// Goal archived.
    Archived,
}

impl GoalStatus {
    /// Wire valid_transition by using it in transition.
    pub fn check_valid_transition(&self, next: &GoalStatus) -> bool {
        self.valid_transition(next)
    }

    /// Returns true if a transition from self to `next` is valid per §A.1 state machine.
    pub fn valid_transition(&self, next: &GoalStatus) -> bool {
        matches!(
            (self, next),
            (GoalStatus::Discovered, GoalStatus::Evaluating)
                | (GoalStatus::Discovered, GoalStatus::Cancelled)
                | (GoalStatus::Evaluating, GoalStatus::Discovered)
                | (GoalStatus::Evaluating, GoalStatus::Accepted)
                | (GoalStatus::Evaluating, GoalStatus::Rejected)
                | (GoalStatus::Evaluating, GoalStatus::Cancelled)
                | (GoalStatus::Evaluating, GoalStatus::Deferred)
                | (GoalStatus::Accepted, GoalStatus::Queued)
                | (GoalStatus::Accepted, GoalStatus::Deferred)
                | (GoalStatus::Accepted, GoalStatus::Cancelled)
                | (GoalStatus::Queued, GoalStatus::Blocked)
                | (GoalStatus::Queued, GoalStatus::Deferred)
                | (GoalStatus::Queued, GoalStatus::Cancelled)
                | (GoalStatus::Queued, GoalStatus::Active)
                | (GoalStatus::Blocked, GoalStatus::Discovered)
                | (GoalStatus::Blocked, GoalStatus::Queued)
                | (GoalStatus::Blocked, GoalStatus::Deferred)
                | (GoalStatus::Blocked, GoalStatus::Cancelled)
                | (GoalStatus::Deferred, GoalStatus::Discovered)
                | (GoalStatus::Deferred, GoalStatus::Accepted)
                | (GoalStatus::Deferred, GoalStatus::Cancelled)
                | (GoalStatus::Active, GoalStatus::Cancelled)
                | (GoalStatus::Active, GoalStatus::Verifying)
                | (GoalStatus::Active, GoalStatus::Failed)
                | (GoalStatus::Verifying, GoalStatus::Completed)
                | (GoalStatus::Verifying, GoalStatus::Failed)
                | (GoalStatus::Completed, GoalStatus::Archived)
                | (GoalStatus::Failed, GoalStatus::Discovered)
                | (GoalStatus::Cancelled, GoalStatus::Discovered)
                | (GoalStatus::Rejected, GoalStatus::Discovered)
                | (GoalStatus::Rejected, GoalStatus::Archived)
                | (GoalStatus::Archived, GoalStatus::Discovered)
        )
    }

    /// Returns true if this status is a finished state (no further
    /// evaluation happens from it in the normal cycle).
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            GoalStatus::Completed
                | GoalStatus::Failed
                | GoalStatus::Cancelled
                | GoalStatus::Rejected
                | GoalStatus::Archived
        )
    }
}

/// Agent goal definition.
#[derive(Debug, Clone)]
pub struct AgentGoal {
    /// Unique identifier.
    pub id: String,

    /// Title of the goal.
    pub title: String,

    /// Description of the goal.
    pub description: String,

    /// Current status.
    pub status: GoalStatus,

    /// Priority score (0.0-1.0).
    pub priority: f32,

    /// Source of the goal.
    pub source: ObjectiveSource,

    /// Expected value.
    pub expected_value: f32,

    /// Risk level (0.0-1.0).
    pub risk: f32,

    /// Learning value.
    pub learning_value: f32,

    /// Probability of successful completion (§3.2 SHOULD-list, doc L88-100):
    /// for opportunity-derived goals, computed from the intake risk assessment
    /// and capability readiness; 0.0 for goals whose source does not assess it.
    pub probability_of_success: f32,

    /// Required capabilities.
    pub required_capabilities: Vec<String>,

    /// Dependencies (goal IDs).
    pub dependencies: Vec<String>,

    /// Deadline (optional).
    pub deadline: Option<chrono::DateTime<chrono::Utc>>,

    /// Execution history.
    pub execution_history: Vec<ExecutionRecord>,

    /// Completion state.
    pub completion_state: Option<String>,

    /// Creation timestamp (§4 — persistent queue requirement).
    pub creation_timestamp: Option<chrono::DateTime<chrono::Utc>>,

    /// Last evaluation timestamp (§4 — persistent queue requirement).
    pub last_evaluation: Option<chrono::DateTime<chrono::Utc>>,

    /// Estimated cost (§4 — objective queue requirement).
    pub estimated_cost: Option<f32>,

    /// Resource requirements (§4 — objective queue requirement).
    pub resource_requirements: Vec<String>,
}

impl Default for AgentGoal {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            description: String::new(),
            status: GoalStatus::Discovered,
            priority: 0.0,
            source: ObjectiveSource::SystemTrigger,
            expected_value: 0.0,
            risk: 0.5,
            learning_value: 0.0,
            probability_of_success: 0.0,
            required_capabilities: Vec::new(),
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: None,
            last_evaluation: None,
            estimated_cost: None,
            resource_requirements: Vec::new(),
        }
    }
}

/// Record of a status transition.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ExecutionRecord {
    /// Timestamp of the transition.
    pub timestamp: chrono::DateTime<chrono::Utc>,

    /// Previous status.
    pub from_status: GoalStatus,

    /// New status.
    pub to_status: GoalStatus,
}

/// Objective queue.
pub struct ObjectiveQueue {
    /// Goals in the queue.
    pub goals: std::collections::HashMap<String, AgentGoal>,
    /// SQLite database connection (for durable persistence).
    pub db: Option<rusqlite::Connection>,
    /// Count of real terminal task transitions (Completed or Failed) routed
    /// through `transition()` — the single state-machine choke point shared
    /// by the loop path (verify) and the MCP path (update_goal_status).
    /// (doc §21: task completion is distinct from cognitive completion.)
    pub terminal_transition_count: u32,
}

impl Default for ObjectiveQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl ObjectiveQueue {
    /// Hard cap on persisted goals so the objectives table cannot grow
    /// without bound across sessions.
    const MAX_PERSISTED_OBJECTIVES: usize = 5000;

    /// Create a new persistent queue backed by SQLite (§4 — survives cycles).
    /// Falls back to in-memory only if the database cannot be opened.
    pub fn new() -> Self {
        // Resolve database beside the executable (not the CWD). A bare
        // relative path previously created robot_brain.db in the process
        // working directory (e.g. project root during cargo check), which
        // is wrong: the DB must always live beside robot_brain.exe.
        let db_path = std::env::current_exe()
            .ok()
            .and_then(|p| {
                let canonical = std::fs::canonicalize(&p).unwrap_or(p);
                canonical.parent().map(|parent| parent.to_path_buf())
            })
            .map(|exe_dir| exe_dir.join("robot_brain.db"))
            .unwrap_or_else(|| std::path::PathBuf::from("robot_brain.db"));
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

            conn.execute(
                "INSERT OR REPLACE INTO objectives (
                    id, title, description, priority, source, status,
                    deadline, expected_value, risk, learning_value,
                    required_capabilities, dependencies, execution_history,
                    completion_state, creation_timestamp, last_evaluation,
                    estimated_cost, resource_requirements, probability_of_success
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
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
                ],
            )
            .map_err(|e| format!("INSERT objectives: {e}"))?;
        }

        self.goals.insert(goal.id.clone(), goal.clone());
        Ok(())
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
                "SELECT id, title, description, priority, source, status, deadline, expected_value, risk, learning_value, probability_of_success, required_capabilities, dependencies, execution_history, completion_state, creation_timestamp, last_evaluation, estimated_cost, resource_requirements FROM objectives WHERE id = ?1",
                [id],
                |row| {
                    Ok(AgentGoal {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        description: row.get(2)?,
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
                        priority: row.get(3)?,
                        source: match row.get::<_, String>(4)?.as_str() {
                            "HumanOrigin" => ObjectiveSource::HumanOrigin,
                            "ExternalOpportunity" => ObjectiveSource::ExternalOpportunity,
                            "SystemTrigger" => ObjectiveSource::SystemTrigger,
                            "LearningTarget" => ObjectiveSource::LearningTarget,
                            "ImprovementTarget" => ObjectiveSource::ImprovementTarget,
                            "StrategicObjective" => ObjectiveSource::StrategicObjective,
                            "Research" => ObjectiveSource::Research,
                            _ => ObjectiveSource::SystemTrigger,
                        },
                        expected_value: row.get(7)?,
                        risk: row.get(8)?,
                        learning_value: row.get(9)?,
                        probability_of_success: row.get(10)?,
                        required_capabilities: serde_json::from_str(&row.get::<_, String>(11)?).unwrap_or_default(),
                        dependencies: serde_json::from_str(&row.get::<_, String>(12)?).unwrap_or_default(),
                        deadline: row.get::<_, Option<String>>(6)?.and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok().map(|dt| dt.with_timezone(&chrono::Utc))),
                        execution_history: serde_json::from_str(&row.get::<_, String>(13)?).unwrap_or_default(),
                        completion_state: row.get::<_, Option<String>>(14)?,
                        creation_timestamp: row.get::<_, Option<String>>(15)?.and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok().map(|dt| dt.with_timezone(&chrono::Utc))),
                        last_evaluation: row.get::<_, Option<String>>(16)?.and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok().map(|dt| dt.with_timezone(&chrono::Utc))),
                        estimated_cost: row.get::<_, Option<String>>(17)?.and_then(|s| s.parse().ok()),
                        resource_requirements: serde_json::from_str(&row.get::<_, String>(18)?).unwrap_or_default(),
                    })
                },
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
        let deadline = goal.deadline.map(|d| d.to_rfc3339());
        let resource_reqs = serde_json::to_string(&goal.resource_requirements)
            .map_err(|e| format!("serialize resource_requirements: {e}"))?;
        let estimated_cost = goal.estimated_cost.map(|c| c.to_string());

        if let Some(ref conn) = self.db {
            conn.execute(
                "UPDATE objectives SET title=?2, description=?3, priority=?4, source=?5, status=?6, deadline=?7, expected_value=?8, risk=?9, learning_value=?10, probability_of_success=?19, required_capabilities=?11, dependencies=?12, execution_history=?13, completion_state=?14, creation_timestamp=?15, last_evaluation=?16, estimated_cost=?17, resource_requirements=?18 WHERE id=?1",
                rusqlite::params![
                    id, goal.title, goal.description, goal.priority, source_str,
                    format!("{:?}", goal.status), deadline, goal.expected_value, goal.risk,
                    goal.learning_value, required_caps, deps, hist, completion,
                    goal.creation_timestamp.map(|d| d.to_rfc3339()).unwrap_or_default(),
                    goal.last_evaluation.map(|d| d.to_rfc3339()).unwrap_or_default(),
                    estimated_cost, resource_reqs, goal.probability_of_success,
                ],
            )
            .map_err(|e| format!("UPDATE objectives: {e}"))?;
        }

        self.goals.insert(id.to_string(), goal);
        Ok(())
    }

    /// Transition a goal to a new status — updates both in-memory and SQLite.
    pub fn transition(&mut self, id: &str, new_status: GoalStatus) -> Result<(), String> {
        if let Some(goal) = self.goals.get_mut(id) {
            // Wire: check valid_transition before transitioning
            let is_valid = goal.status.check_valid_transition(&new_status);
            if !is_valid {
                return Err(format!(
                    "Invalid transition from {:?} to {:?}",
                    goal.status, new_status
                ));
            }
            // G13 (doc §21): count real terminal task transitions at the single
            // state-machine choke point. Completed/Failed are the task-terminal
            // outcomes; Cancelled/Rejected/Archived are administrative
            // dispositions, not task completions.
            let is_task_terminal = matches!(new_status, GoalStatus::Completed | GoalStatus::Failed);
            let old_status = goal.status.clone();
            let status_label = format!("{:?}", new_status);
            goal.status = new_status.clone();
            // Record in execution history
            goal.execution_history.push(ExecutionRecord {
                timestamp: chrono::Utc::now(),
                from_status: old_status,
                to_status: new_status,
            });
            if is_task_terminal {
                self.terminal_transition_count = self.terminal_transition_count.saturating_add(1);
            }

            // Write to SQLite
            if let Some(ref conn) = self.db {
                conn.execute(
                    "UPDATE objectives SET status=?2, execution_history=?3 WHERE id=?1",
                    rusqlite::params![
                        id,
                        status_label,
                        serde_json::to_string(&goal.execution_history)
                            .map_err(|e| format!("serialize execution_history: {e}"))?,
                    ],
                )
                .map_err(|e| format!("UPDATE objectives status: {e}"))?;
            }

            Ok(())
        } else {
            Err(format!("Goal {} not found", id))
        }
    }

    /// Activate a goal for execution per the A.1 state machine, under the
    /// caller's single mutex acquisition: Evaluating -> Accepted -> Queued ->
    /// Active when select_objective parked the goal in Evaluating, or
    /// Queued -> Active when the goal was already queued (e.g. enqueued by a
    /// tool or unblocked). The entire chain lives behind ONE guard acquisition
    /// by the caller: chaining queue_guard() calls inside closures would
    /// re-lock the non-reentrant mutex from the owning thread and
    /// self-deadlock the loop thread holding the queue mutex.
    pub fn activate_for_execution(&mut self, id: &str) -> Result<(), String> {
        let current = match self.goals.get(id) {
            Some(goal) => goal.status.clone(),
            None => return Err(format!("Goal {id} not found")),
        };
        match current {
            GoalStatus::Evaluating => {
                self.transition(id, GoalStatus::Accepted)?;
                self.transition(id, GoalStatus::Queued)?;
                self.transition(id, GoalStatus::Active)
            }
            GoalStatus::Queued => self.transition(id, GoalStatus::Active),
            other => Err(format!(
                "goal '{id}' is in state {other:?} and cannot be activated for execution"
            )),
        }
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

    /// Iterate over all goals.
    pub fn iter(&self) -> impl Iterator<Item = &AgentGoal> {
        self.goals.values()
    }

    /// Number of goals in the queue.
    pub fn len(&self) -> usize {
        self.goals.len()
    }

    /// Returns true if the queue is empty.
    pub fn is_empty(&self) -> bool {
        self.goals.is_empty()
    }

    /// Reload all goals from SQLite into memory (§4 — persistence continuity).
    pub fn reload(&mut self) -> Result<(), String> {
        if let Some(ref conn) = self.db {
            let mut stmt = conn
                .prepare("SELECT id, title, description, priority, source, status, deadline, expected_value, risk, learning_value, probability_of_success, required_capabilities, dependencies, execution_history, completion_state, creation_timestamp, last_evaluation, estimated_cost, resource_requirements FROM objectives")
                .map_err(|e| format!("prepare reload: {e}"))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok(AgentGoal {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        description: row.get(2)?,
                        priority: row.get(3)?,
                        source: match row.get::<_, String>(4)?.as_str() {
                            "HumanOrigin" => ObjectiveSource::HumanOrigin,
                            "ExternalOpportunity" => ObjectiveSource::ExternalOpportunity,
                            "SystemTrigger" => ObjectiveSource::SystemTrigger,
                            "LearningTarget" => ObjectiveSource::LearningTarget,
                            "ImprovementTarget" => ObjectiveSource::ImprovementTarget,
                            "StrategicObjective" => ObjectiveSource::StrategicObjective,
                            "Research" => ObjectiveSource::Research,
                            _ => ObjectiveSource::SystemTrigger,
                        },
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
                        expected_value: row.get(7)?,
                        risk: row.get(8)?,
                        learning_value: row.get(9)?,
                        probability_of_success: row.get(10)?,
                        required_capabilities: serde_json::from_str(&row.get::<_, String>(11)?)
                            .unwrap_or_default(),
                        dependencies: serde_json::from_str(&row.get::<_, String>(12)?)
                            .unwrap_or_default(),
                        execution_history: serde_json::from_str(&row.get::<_, String>(13)?)
                            .unwrap_or_default(),
                        completion_state: row.get::<_, Option<String>>(14)?,
                        deadline: row.get::<_, Option<String>>(6)?.and_then(|s| {
                            chrono::DateTime::parse_from_rfc3339(&s)
                                .ok()
                                .map(|d| d.with_timezone(&chrono::Utc))
                        }),
                        creation_timestamp: row.get::<_, Option<String>>(15)?.and_then(|s| {
                            chrono::DateTime::parse_from_rfc3339(&s)
                                .ok()
                                .map(|d| d.with_timezone(&chrono::Utc))
                        }),
                        last_evaluation: row.get::<_, Option<String>>(16)?.and_then(|s| {
                            chrono::DateTime::parse_from_rfc3339(&s)
                                .ok()
                                .map(|d| d.with_timezone(&chrono::Utc))
                        }),
                        estimated_cost: row
                            .get::<_, Option<String>>(17)?
                            .and_then(|s| s.parse().ok()),
                        resource_requirements: serde_json::from_str(&row.get::<_, String>(18)?)
                            .unwrap_or_default(),
                    })
                })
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
                probability_of_success REAL DEFAULT 0.0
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

// Background worker types (Architecture Chapter 23) live in
// `crate::scheduler::{WorkerType, WorkerTask, WorkerPriority,
// WorkerSupervisor, schedule_task}` — the live worker subsystem
// (src/workers/) uses those types. The duplicate TaskQueue/WorkerType
// copies formerly kept here had zero callers (grep-verified) and are
// removed to eliminate the duplication.
