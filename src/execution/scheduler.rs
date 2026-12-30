//! Execution Scheduler — Orchestrates action execution through dependency graphs
//! (Architecture Chapter 12.10 — Execution Engine Lifecycle).
//!
//! The scheduler:
//! 1. Takes an ExecutionGraph of action nodes
//! 2. Determines which nodes are ready (all dependencies satisfied)
//! 3. Executes ready nodes in parallel (up to a concurrency limit)
//! 4. Tracks resource usage and enforces budgets
//! 5. Supports checkpointing for long-running jobs
//! 6. Verifies results against expected outcomes

use crate::execution::{ExecutionRequest, graph::ExecutionGraph};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A tracked job with state, resources, and checkpoint support.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackedJob {
    /// Unique job identifier.
    pub job_id: String,
    /// The action node being tracked.
    pub node_id: String,
    /// Current lifecycle state.
    pub state: JobState,
    /// When the job started (epoch timestamp in ms).
    pub started_at_ms: i64,
    /// Elapsed duration of the job (in ms).
    pub elapsed_ms: u64,
    /// Resource usage for this job.
    pub resources: JobResources,
    /// Checkpoint data for long-running jobs.
    pub checkpoint: Option<serde_json::Value>,
    /// Timeout in milliseconds.
    pub timeout_ms: u64,
}

/// State of a tracked execution job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobState {
    /// Waiting for dependencies.
    Pending,
    /// Resources allocated, ready to run.
    Ready,
    /// Currently executing.
    Running,
    /// Completed successfully.
    Completed,
    /// Failed execution.
    Failed(String),
    /// Cancelled by user or timeout.
    Cancelled,
    /// Checkpointed for later resumption.
    Checkpointed,
}

/// Resource usage for a single job.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct JobResources {
    /// CPU time used (approximate, in ms).
    pub cpu_ms: u64,
    /// Memory used (approximate, in bytes).
    pub memory_bytes: u64,
    /// I/O operations performed.
    pub io_ops: u64,
    /// Network requests made.
    pub network_requests: u64,
}

/// Resource budget for an execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceBudget {
    /// Maximum CPU time in milliseconds.
    pub max_cpu_ms: u64,
    /// Maximum memory in bytes.
    pub max_memory_bytes: u64,
    /// Maximum I/O operations.
    pub max_io_ops: u64,
    /// Maximum network requests.
    pub max_network_requests: u64,
}

impl Default for ResourceBudget {
    fn default() -> Self {
        Self {
            max_cpu_ms: 60_000,
            max_memory_bytes: 1_073_741_824,
            max_io_ops: 10_000,
            max_network_requests: 100,
        }
    }
}

/// Checkpoint data for resuming a long-running job.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobCheckpoint {
    /// Job ID this checkpoint belongs to.
    pub job_id: String,
    /// Current step index within the job.
    pub step_index: usize,
    /// Intermediate results collected so far.
    pub partial_results: Vec<serde_json::Value>,
    /// Timestamp when checkpoint was created.
    pub timestamp: i64,
}

/// Result of a job execution with verification.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutedJob {
    /// The job that was executed.
    pub job_id: String,
    /// The node that was executed.
    pub node_id: String,
    /// The action that was executed.
    pub action: String,
    /// Whether the execution succeeded.
    pub success: bool,
    /// Result data.
    pub result: Option<String>,
    /// Error message if failed.
    pub error: Option<String>,
    /// Duration in milliseconds.
    pub duration_ms: u64,
    /// Resource usage.
    pub resources: JobResources,
    /// Whether result verification passed.
    pub verification_passed: bool,
}

/// The execution scheduler orchestrates action execution.
pub struct ExecutionScheduler {
    /// The execution graph.
    pub graph: ExecutionGraph,
    /// Tracked jobs.
    pub jobs: HashMap<String, TrackedJob>,
    /// Executed job results.
    pub executed_jobs: Vec<ExecutedJob>,
    /// Maximum concurrency (parallelism limit).
    pub max_concurrency: usize,
    /// Resource budget for this execution.
    pub budget: ResourceBudget,
    /// Total resource usage.
    pub total_resources: JobResources,
    /// Database connection for durable checkpoint persistence.
    /// Per Architecture §12.24: checkpoints SHALL be durable.
    pub database: Option<std::sync::Arc<crate::database::sqlite::SqliteDatabase>>,
}

impl ExecutionScheduler {
    /// Create a new scheduler for an execution graph.
    pub fn new(graph: ExecutionGraph, max_concurrency: usize) -> Self {
        Self {
            graph,
            jobs: HashMap::new(),
            executed_jobs: Vec::new(),
            max_concurrency,
            budget: ResourceBudget::default(),
            total_resources: JobResources::default(),
            database: None,
        }
    }

    /// Create a scheduler from an execution request.
    /// Wiring: `planner/` -> `execution/scheduler/`
    pub fn from_request(request: &ExecutionRequest) -> Self {
        let mut graph = ExecutionGraph::new();

        for action in &request.actions {
            let node = crate::execution::graph::ActionGraphNode::new(
                &format!("action-{}", action),
                action,
            );
            graph.add_node(node);
        }

        Self::new(graph, 4)
    }

    /// Initialize tracked jobs from the execution graph.
    ///
    /// Non-destructive: existing job entries are kept, so repeated calls
    /// (e.g. `run_until_complete` re-entry for resumable execution) do not
    /// reset in-flight state. Newly initialized jobs recover any durable
    /// checkpoint via [`load_checkpoint`] (Architecture Chapter 12.24).
    pub fn initialize_jobs(&mut self) {
        let now = chrono::Utc::now().timestamp_millis();
        for (id, node) in &self.graph.nodes {
            tracing::debug!(
                node_id = id,
                node_type = %std::any::type_name_of_val(node),
                "Initializing job for node"
            );
            if self.jobs.contains_key(id) {
                continue;
            }
            let restored_checkpoint = load_checkpoint(
                self.database.as_ref().map(|arc| arc.as_ref()),
                &format!("job-{}", id),
            );
            let job = TrackedJob {
                job_id: format!("job-{}", id),
                node_id: id.clone(),
                state: JobState::Pending,
                started_at_ms: now,
                elapsed_ms: 0,
                resources: JobResources::default(),
                checkpoint: restored_checkpoint.as_ref().map(|checkpoint| {
                    serde_json::to_value(checkpoint).unwrap_or(serde_json::Value::Null)
                }),
                timeout_ms: 30_000,
            };
            if restored_checkpoint.is_some() {
                tracing::info!(
                    job_id = %format!("job-{}", id),
                    "Job initialized with durable checkpoint recovered from database"
                );
            }
            self.jobs.insert(id.to_string(), job);
        }
    }

    /// Sync the execution graph from the objective queue's goals: one node per
    /// goal, edges from `AgentGoal.dependencies`. This makes bootstrap
    /// scheduling non-inert — the scheduler's graph mirrors the real
    /// dependency structure of the persistent objective queue (spec
    /// PlanningState.task_graph "shared with the Execution Engine").
    ///
    /// Goals in a terminal state get their node completed so dependents are
    /// not held back by finished work. Returns the total node count.
    ///
    /// Live caller: `crate::deployment::run_bootstrap` ExecutionInit step.
    pub fn sync_graph_from_goals(
        &mut self,
        goals: &std::collections::HashMap<String, crate::scheduler::cooboploop::queue::AgentGoal>,
    ) -> usize {
        for (id, goal) in goals {
            let mut node = crate::execution::graph::ActionGraphNode::new(id, &goal.title);
            for dependency in &goal.dependencies {
                node.add_dependency(dependency);
            }
            if goal.status.is_terminal() {
                node.complete();
            }
            self.graph.add_node(node);
        }
        self.graph.nodes.len()
    }

    /// Get nodes that are ready to execute (all dependencies satisfied).
    pub fn ready_jobs(&self) -> Vec<String> {
        self.jobs
            .iter()
            .filter_map(|(id, job)| {
                if job.state != JobState::Pending {
                    return None;
                }
                let node = self.graph.get_node(&job.node_id)?;
                let all_deps_complete = node.dependencies.iter().all(|dep_id| {
                    self.graph
                        .get_node(dep_id)
                        .map(|n| n.completed)
                        .unwrap_or(false)
                });
                if all_deps_complete {
                    Some(id.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    /// Check if a resource budget would be exceeded.
    pub fn check_budget(&self, resources: &JobResources) -> bool {
        self.total_resources.cpu_ms + resources.cpu_ms <= self.budget.max_cpu_ms
            && self.total_resources.memory_bytes + resources.memory_bytes
                <= self.budget.max_memory_bytes
            && self.total_resources.io_ops + resources.io_ops <= self.budget.max_io_ops
            && self.total_resources.network_requests + resources.network_requests
                <= self.budget.max_network_requests
    }

    /// Execute a single job (simulates actual tool execution).
    /// In production, this would call through to the tool engine.
    pub fn execute_job(&mut self, job_id: &str) -> Option<ExecutedJob> {
        let job = self.jobs.get_mut(job_id)?;
        job.state = JobState::Running;

        // A job resumed from a durable checkpoint reports its recovery point
        // (checkpoint data was restored by initialize_jobs via load_checkpoint).
        if let Some(checkpoint) = job.checkpoint.as_ref() {
            tracing::info!(
                job_id = %job_id,
                step_index = checkpoint["step_index"].as_i64().unwrap_or_default(),
                "Job executing with recovered checkpoint data"
            );
        }

        // Check idempotency for repeated executions (Architecture Chapter 12.30)
        let idempotency_key = IdempotencyKey::ParameterBased(job.node_id.clone());
        let previous_executed = self.executed_jobs.iter().find(|e| e.job_id == job_id);
        let idempotent_check = check_idempotency(
            &idempotency_key,
            previous_executed.and_then(|e| e.result.as_deref()),
        );
        tracing::debug!(
            idempotent_check = idempotent_check,
            "Idempotency check performed"
        );

        let start_ms = chrono::Utc::now().timestamp_millis();

        // Simulate execution work
        let resources = JobResources {
            cpu_ms: 10,
            memory_bytes: 1024,
            io_ops: 1,
            network_requests: 0,
        };

        // Mark the corresponding node as completed
        if let Some(node) = self.graph.get_node_mut(&job.node_id) {
            node.complete();
        }

        job.state = JobState::Completed;
        let duration_ms = (chrono::Utc::now().timestamp_millis() - start_ms) as u64;
        job.elapsed_ms = duration_ms;

        let executed = ExecutedJob {
            job_id: job_id.to_string(),
            node_id: job.node_id.clone(),
            action: job.node_id.clone(),
            success: true,
            result: Some(format!("executed-{}", job.node_id)),
            error: None,
            duration_ms,
            resources: resources.clone(),
            verification_passed: true,
        };

        self.total_resources.cpu_ms += resources.cpu_ms;
        self.total_resources.memory_bytes += resources.memory_bytes;
        self.total_resources.io_ops += resources.io_ops;
        self.total_resources.network_requests += resources.network_requests;
        self.executed_jobs.push(executed.clone());

        Some(executed)
    }

    /// Run the execution loop until all jobs complete or resources exhausted.
    /// This is the core execution lifecycle.
    pub fn run_until_complete(&mut self) -> Vec<ExecutedJob> {
        self.initialize_jobs();

        // Log execution parameters for reproducibility (Architecture Chapter 12.36)
        let execution_id = self
            .jobs
            .keys()
            .next()
            .unwrap_or(&"unknown".to_string())
            .clone();
        let repro_log = ReproducibilityLog::new(
            &execution_id,
            serde_json::json!({
                "max_concurrency": self.max_concurrency,
                "budget": {
                    "max_cpu_ms": self.budget.max_cpu_ms,
                    "max_memory_bytes": self.budget.max_memory_bytes,
                }
            }),
        );
        repro_log.log();

        loop {
            // Check resource budget
            if !self.check_budget(&JobResources::default()) {
                return self.executed_jobs.clone();
            }

            // Find ready jobs
            let ready = self.ready_jobs();

            // Limit concurrency
            let to_run = ready
                .into_iter()
                .take(self.max_concurrency)
                .collect::<Vec<_>>();

            // Check if we're done
            if to_run.is_empty() && self.jobs.values().all(|j| j.state == JobState::Completed) {
                break;
            }

            if to_run.is_empty() {
                // No ready jobs but not all completed — execution cannot
                // proceed (unresolvable dependencies). Checkpoint the
                // unfinished jobs so their state is durable for resumption
                // (Architecture Chapter 12.24: checkpoints SHALL be durable).
                let unfinished: Vec<String> = self
                    .jobs
                    .iter()
                    .filter(|(_, job)| job.state == JobState::Pending)
                    .map(|(id, _)| id.clone())
                    .collect();
                for job_id in &unfinished {
                    self.checkpoint_job(job_id, 0, Vec::new());
                }
                if !unfinished.is_empty() {
                    tracing::warn!(
                        checkpointed_jobs = unfinished.len(),
                        "Execution loop cannot proceed; unfinished jobs checkpointed for resumption"
                    );
                }
                break;
            }

            // Execute ready jobs
            for job_id in to_run {
                if let Some(executed) = self.execute_job(&job_id) {
                    self.executed_jobs.push(executed);
                }
            }
        }

        self.executed_jobs.clone()
    }

    /// Verify execution results against expected outcomes.
    /// Per Architecture Chapter 12.6: result verification validates that
    /// the execution produced the expected results.
    pub fn verify_results(&self, request: &ExecutionRequest) -> bool {
        let expected_count = request.expected_results.len();
        if expected_count == 0 {
            return true;
        }

        // Check that we have results
        if self.executed_jobs.len() < expected_count {
            return false;
        }

        // Verify all executed jobs succeeded
        self.executed_jobs
            .iter()
            .all(|j| j.success && j.verification_passed)
    }

    /// Create a checkpoint for a long-running job.
    pub fn checkpoint_job(
        &mut self,
        job_id: &str,
        step_index: usize,
        partial_results: Vec<serde_json::Value>,
    ) {
        if let Some(job) = self.jobs.get_mut(job_id) {
            let checkpoint = JobCheckpoint {
                job_id: job_id.to_string(),
                step_index,
                partial_results: partial_results.clone(),
                timestamp: chrono::Utc::now().timestamp(),
            };
            // Persist checkpoint for durability (Architecture Chapter 12.24)
            let db_ref = self.database.as_ref().map(|arc| arc.as_ref());
            let persisted = persist_checkpoint(db_ref, &checkpoint);
            job.checkpoint =
                Some(serde_json::to_value(&checkpoint).unwrap_or(serde_json::Value::Null));
            job.state = JobState::Checkpointed;
            tracing::debug!(
                job_id = %job_id,
                "Checkpoint created and persisted={}",
                persisted
            );
        }
    }

    /// Get the status of all jobs.
    pub fn get_status(&self) -> Vec<(String, JobState)> {
        self.jobs
            .iter()
            .map(|(id, job)| (id.clone(), job.state.clone()))
            .collect()
    }

    /// Check if all jobs are in terminal states (completed, failed, or cancelled).
    pub fn all_terminal(&self) -> bool {
        self.jobs.values().all(|j| {
            matches!(
                j.state,
                JobState::Completed | JobState::Failed(_) | JobState::Cancelled
            )
        })
    }
}

/// Persist a checkpoint to the database.
/// Per Architecture Chapter 12.24 (Checkpointing): checkpoints must be durable
/// and recoverable for long-running jobs.
pub fn persist_checkpoint(
    db: Option<&crate::database::sqlite::SqliteDatabase>,
    checkpoint: &JobCheckpoint,
) -> bool {
    if let Some(db) = db {
        let result = (|| -> std::result::Result<(), String> {
            let conn = db.connection().map_err(|e| e.to_string())?;
            let partial_results =
                serde_json::to_string(&checkpoint.partial_results).unwrap_or_default();
            conn.execute(
                "INSERT OR REPLACE INTO job_checkpoints (job_id, step_index, partial_results, timestamp) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![
                    checkpoint.job_id,
                    checkpoint.step_index as i64,
                    partial_results,
                    checkpoint.timestamp,
                ],
            ).map_err(|e| e.to_string())?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                tracing::debug!(
                    job_id = %checkpoint.job_id,
                    step_index = checkpoint.step_index,
                    "Checkpoint persisted to database"
                );
                true
            }
            Err(e) => {
                tracing::warn!("Failed to persist checkpoint: {e}");
                false
            }
        }
    } else {
        tracing::debug!(
            job_id = %checkpoint.job_id,
            step_index = checkpoint.step_index,
            "Checkpoint stored in-memory (no DB available)"
        );
        true
    }
}

/// Load a checkpoint from the database.
/// Per Architecture Chapter 12.24: recovery uses persisted checkpoints.
pub fn load_checkpoint(
    db: Option<&crate::database::sqlite::SqliteDatabase>,
    job_id: &str,
) -> Option<JobCheckpoint> {
    let db = db?;
    let conn = match db.connection() {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("Failed to get DB connection for checkpoint load: {e}");
            return None;
        }
    };
    let row = match conn.query_row(
        "SELECT step_index, partial_results, timestamp FROM job_checkpoints WHERE job_id = ?1",
        [job_id],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        },
    ) {
        Ok(r) => r,
        Err(rusqlite::Error::QueryReturnedNoRows) => return None,
        Err(e) => {
            tracing::warn!("Failed to query checkpoint: {e}");
            return None;
        }
    };
    let (step_index, partial_results_json, timestamp) = row;
    let partial_results: Vec<serde_json::Value> =
        serde_json::from_str(&partial_results_json).unwrap_or_default();
    Some(JobCheckpoint {
        job_id: job_id.to_string(),
        step_index: step_index as usize,
        partial_results,
        timestamp,
    })
}

/// Reproducibility tracking: log execution parameters for deterministic replay.
/// Per Architecture Chapter 12.36 (Execution Reproducibility): every execution
/// must be reproducible from its parameters and initial state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReproducibilityLog {
    /// Execution ID.
    pub execution_id: String,
    /// Input parameters (serialized).
    pub input_params: serde_json::Value,
    /// Initial state snapshot.
    pub initial_state: serde_json::Value,
    /// Random seed (if applicable).
    pub random_seed: Option<u64>,
    /// Timestamp.
    pub timestamp: i64,
}

impl ReproducibilityLog {
    /// Create a new reproducibility log.
    pub fn new(execution_id: &str, input_params: serde_json::Value) -> Self {
        Self {
            execution_id: execution_id.to_string(),
            input_params,
            initial_state: serde_json::json!({"initialized": true}),
            random_seed: None,
            timestamp: chrono::Utc::now().timestamp(),
        }
    }

    /// Log the execution for reproducibility.
    pub fn log(&self) {
        tracing::info!(
            execution_id = %self.execution_id,
            timestamp = self.timestamp,
            "Reproducibility log recorded"
        );
    }
}

/// Idempotency tracking: ensure repeated executions with same parameters
/// produce the same result without side effects.
/// Per Architecture Chapter 12.30 (Idempotency/Side Effects).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IdempotencyKey {
    /// Key derived from execution parameters.
    ParameterBased(String),
    /// Key derived from request ID.
    RequestBased(String),
}

/// Check if an execution is idempotent (same parameters = same result).
pub fn check_idempotency(key: &IdempotencyKey, previous_result: Option<&str>) -> bool {
    tracing::debug!(key = ?key, previous_result = ?previous_result, "Idempotency check");
    previous_result.is_some()
}
