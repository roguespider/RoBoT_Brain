//! Background Workers — Per Architecture Chapter 23.
//!
//! Background workers provide non-blocking intelligence for long-running,
//! resource-intensive, and asynchronous operations.
//!
//! MaintenanceWorker is implemented in the `maintenance_worker` submodule with
//! real autonomous maintenance tasks: compaction, aging, checkpointing,
//! and pattern learning (Architecture §23.6.5).

pub mod experience_worker;
pub mod health_worker;
pub mod knowledge_worker;
pub mod learning_worker;
pub mod maintenance_worker;
pub mod memory_worker;
pub mod model_unloader_worker;
pub mod queue;
pub mod scheduler;
pub mod supervisor;

// Re-export worker types from submodules
pub use experience_worker::ExperienceWorker;
pub use health_worker::HealthWorker;
pub use knowledge_worker::KnowledgeGraphWorker;
pub use learning_worker::LearningWorker;
pub use maintenance_worker::{
    MaintenanceResult, MaintenanceScheduler, MaintenanceStats, MaintenanceTaskType,
};
pub use memory_worker::MemoryWorker;
pub use model_unloader_worker::ModelUnloaderWorker;
pub use queue::BackgroundTask;
pub use scheduler::{SchedulingMode, WorkerPriority, WorkerTask, recover_worker, schedule_task};
pub use supervisor::{WorkerStatus, WorkerSupervisor};

use crate::database::sqlite::SqliteDatabase;
use crate::scheduler::WorkerType;

/// The background worker system manages asynchronous cognitive tasks.
#[derive(Debug, Clone, Default)]
pub struct BackgroundWorkerSystem {
    /// Supervisor for all workers.
    pub supervisor: WorkerSupervisor,
    /// Memory worker.
    pub memory_worker: MemoryWorker,
    /// Learning worker.
    pub learning_worker: LearningWorker,
    /// Experience worker.
    pub experience_worker: ExperienceWorker,
    /// Knowledge graph worker.
    pub knowledge_graph_worker: KnowledgeGraphWorker,
    /// Maintenance scheduler — runs autonomous maintenance tasks (Architecture §23.6.5).
    pub maintenance_scheduler: MaintenanceScheduler,
    /// Continuous health monitor — Chapter 31 "Health Monitoring" signals on a
    /// dedicated thread, running without user activity.
    pub health_worker: HealthWorker,
    /// Idle-model unloader — Chapter 31 "Resource Management" model idle
    /// timeout, on a dedicated thread.
    pub model_unloader_worker: ModelUnloaderWorker,
    /// Task queue.
    pub task_queue: Vec<BackgroundTask>,
}

impl BackgroundWorkerSystem {
    /// Create a new background worker system with the default supervisor
    /// capacity ([`crate::scheduler::DEFAULT_MAX_CONCURRENT_WORKERS`],
    /// applied via [`WorkerSupervisor::default`]).
    pub fn new() -> Self {
        Self::with_supervisor(WorkerSupervisor::default())
    }

    /// Create a new background worker system whose supervisor enforces at
    /// most `max_concurrent` concurrently running workers (Architecture
    /// §23.4). Use this when the capacity comes from configuration
    /// (`Config::max_concurrent_workers`).
    pub fn with_capacity(max_concurrent: usize) -> Self {
        Self::with_supervisor(WorkerSupervisor::new(max_concurrent))
    }

    /// Shared constructor: assemble the system around a prepared supervisor
    /// so every entry point builds exactly one field list.
    fn with_supervisor(supervisor: WorkerSupervisor) -> Self {
        Self {
            supervisor,
            memory_worker: MemoryWorker {
                enabled: true,
                priority: "normal".to_string(),
            },
            learning_worker: LearningWorker {
                enabled: true,
                priority: "low".to_string(),
            },
            experience_worker: ExperienceWorker {
                enabled: true,
                priority: "normal".to_string(),
            },
            knowledge_graph_worker: KnowledgeGraphWorker {
                enabled: true,
                priority: "low".to_string(),
            },
            maintenance_scheduler: MaintenanceScheduler::new(),
            health_worker: HealthWorker::new(),
            model_unloader_worker: ModelUnloaderWorker::new(),
            task_queue: Vec::new(),
        }
    }

    /// Enqueue a new background task.
    pub fn enqueue_task(&mut self, task: BackgroundTask) {
        self.task_queue.push(task);
        self.refresh_queue_depths();
    }

    /// Get the number of pending tasks.
    pub fn pending_tasks(&self) -> usize {
        self.task_queue.len()
    }

    /// Process the next pending task.
    pub fn process_next(&mut self) -> Option<BackgroundTask> {
        if self.task_queue.is_empty() {
            return None;
        }
        Some(self.task_queue.remove(0))
    }

    /// Start all enabled workers by submitting initial tasks to the supervisor.
    /// Per Architecture §23.7: workers SHALL be started during bootstrap.
    pub fn start_workers(&mut self, db: &SqliteDatabase) {
        if self.memory_worker.enabled {
            let task = WorkerTask::new(
                "memory-worker-001",
                WorkerType::MemoryWorker,
                serde_json::json!({"action": "start"}),
                WorkerPriority::Immediate,
            );
            let submitted = schedule_task(
                &mut self.supervisor,
                task,
                crate::scheduler::SchedulingMode::Immediate,
            );
            if submitted {
                tracing::info!(target: "runtime", "Worker: memory scheduled");
            } else {
                tracing::warn!(
                    target: "runtime",
                    "Worker: memory scheduling failed (capacity full)"
                );
            }
        }
        if self.learning_worker.enabled {
            let task = WorkerTask::new(
                "learning-worker-001",
                WorkerType::LearningWorker,
                serde_json::json!({"action": "start"}),
                WorkerPriority::Normal,
            );
            let submitted = schedule_task(
                &mut self.supervisor,
                task,
                crate::scheduler::SchedulingMode::Immediate,
            );
            if submitted {
                tracing::info!(target: "runtime", "Worker: learning scheduled");
            } else {
                tracing::warn!(
                    target: "runtime",
                    "Worker: learning scheduling failed (capacity full)"
                );
            }
        }
        if self.experience_worker.enabled {
            let task = WorkerTask::new(
                "experience-worker-001",
                WorkerType::ExperienceWorker,
                serde_json::json!({"action": "start"}),
                WorkerPriority::Normal,
            );
            let submitted = schedule_task(
                &mut self.supervisor,
                task,
                crate::scheduler::SchedulingMode::Immediate,
            );
            if submitted {
                tracing::info!(target: "runtime", "Worker: experience scheduled");
            } else {
                tracing::warn!(
                    target: "runtime",
                    "Worker: experience scheduling failed (capacity full)"
                );
            }
        }
        if self.knowledge_graph_worker.enabled {
            let task = WorkerTask::new(
                "kg-worker-001",
                crate::scheduler::WorkerType::KnowledgeGraphWorker,
                serde_json::json!({"action": "start"}),
                WorkerPriority::Normal,
            );
            let submitted = schedule_task(
                &mut self.supervisor,
                task,
                crate::scheduler::SchedulingMode::Immediate,
            );
            if submitted {
                tracing::info!(target: "runtime", "Worker: knowledge graph scheduled");
            } else {
                tracing::warn!(
                    target: "runtime",
                    "Worker: knowledge graph scheduling failed (capacity full)"
                );
            }
        }
        if self.maintenance_scheduler.worker().enabled {
            let task = WorkerTask::new(
                "maintenance-worker-001",
                crate::scheduler::WorkerType::MaintenanceWorker,
                serde_json::json!({"action": "start"}),
                WorkerPriority::Low,
            );
            let submitted = schedule_task(
                &mut self.supervisor,
                task,
                crate::scheduler::SchedulingMode::Immediate,
            );
            if submitted {
                tracing::info!(target: "runtime", "Worker: maintenance scheduled");
            } else {
                tracing::warn!(
                    target: "runtime",
                    "Worker: maintenance scheduling failed (capacity full)"
                );
            }
        }
        if self.health_worker.enabled {
            // Chapter 31 continuous health monitor: spawn the periodic loop
            // thread (accumulates health_reports/metrics rows on an idle
            // server without user activity), then record the coordination
            // task. The scheduler's WorkerType enum lives outside this
            // change set and has no health variant, so the task is tracked
            // under MaintenanceWorker with a distinct task_id and payload
            // identifying the health monitor.
            self.health_worker.start(db);
            let task = WorkerTask::new(
                "health-worker-001",
                WorkerType::MaintenanceWorker,
                serde_json::json!({"action": "start", "worker": "health_monitor"}),
                WorkerPriority::Low,
            );
            let submitted = schedule_task(
                &mut self.supervisor,
                task,
                crate::scheduler::SchedulingMode::Immediate,
            );
            if submitted {
                tracing::info!(target: "runtime", "Worker: health monitor scheduled");
            } else {
                tracing::warn!(
                    target: "runtime",
                    "Worker: health monitor scheduling failed (capacity full)"
                );
            }
        }
        if self.model_unloader_worker.enabled {
            // Chapter 31 resource management: spawn the idle-model unloader
            // loop thread, then record the coordination task. The scheduler's
            // WorkerType enum lives outside this change set and has no model
            // variant, so the task is tracked under MaintenanceWorker with a
            // distinct task_id and payload identifying the unloader (same
            // precedent as the health monitor above).
            self.model_unloader_worker.start();
            let task = WorkerTask::new(
                "model-unloader-worker-001",
                WorkerType::MaintenanceWorker,
                serde_json::json!({"action": "start", "worker": "model_unloader"}),
                WorkerPriority::Low,
            );
            let submitted = schedule_task(
                &mut self.supervisor,
                task,
                crate::scheduler::SchedulingMode::Immediate,
            );
            if submitted {
                tracing::info!(target: "runtime", "Worker: model unloader scheduled");
            } else {
                tracing::warn!(
                    target: "runtime",
                    "Worker: model unloader scheduling failed (capacity full)"
                );
            }
        }

        let results = self.process_tasks(db);
        for (task_id, success) in &results {
            tracing::info!(target: "runtime", task_id, success, "Worker task executed");
        }
    }

    /// Process pending tasks from the supervisor and run scheduled maintenance.
    /// Per Architecture §23.7: workers execute tasks asynchronously with DB-backed results.
    /// Per Architecture §23.8: queued tasks, completions, failures, and live
    /// worker state are persisted through the SQLite worker-coordination tables
    /// ([`crate::database::repositories`]). Coordination bookkeeping failures
    /// are logged, never fatal to the cognitive pipeline.
    pub fn process_tasks(&mut self, db: &SqliteDatabase) -> Vec<(String, bool)> {
        // §23.8 pre-execution: record the queued tasks and mark the worker
        // system as processing. The immutable borrow from pending_tasks() ends
        // with the loop, before execute_pending() takes &mut self.
        let coord_conn = db.connection().ok();
        if let Some(conn) = coord_conn.as_ref() {
            for task in self.supervisor.pending_tasks() {
                let payload = task.payload.to_string();
                if let Err(err) = crate::database::repositories::insert_worker_task(
                    conn,
                    task.worker_type.label(),
                    task.priority.label(),
                    Some(payload.as_str()),
                ) {
                    tracing::warn!(
                        target: "runtime",
                        task_id = %task.task_id,
                        error = %err,
                        "Worker task coordination record failed"
                    );
                }
            }
            if let Err(err) = crate::database::repositories::upsert_worker_status(
                conn,
                "worker_system",
                "processing",
                None,
            ) {
                tracing::warn!(
                    target: "runtime",
                    error = %err,
                    "Worker status coordination record failed"
                );
            }
        } else {
            tracing::warn!(
                target: "runtime",
                "Worker coordination DB unavailable; skipping pre-execution records"
            );
        }

        let results = self.supervisor.execute_pending();
        self.refresh_queue_depths();

        // §23.8 post-execution: record completions, failures, and the settled
        // worker state.
        if let Some(conn) = coord_conn.as_ref() {
            for (task_id, success) in &results {
                if *success {
                    if let Err(err) = crate::database::repositories::insert_worker_history(
                        conn,
                        task_id.as_str(),
                        "worker_system",
                        "task completed",
                        None,
                    ) {
                        tracing::warn!(
                            target: "runtime",
                            task_id = %task_id,
                            error = %err,
                            "Worker history coordination record failed"
                        );
                    }
                } else if let Err(err) = crate::database::repositories::insert_worker_error(
                    conn,
                    "worker_system",
                    Some(task_id.as_str()),
                    "task reported failure",
                ) {
                    tracing::warn!(
                        target: "runtime",
                        task_id = %task_id,
                        error = %err,
                        "Worker error coordination record failed"
                    );
                }
            }
            if let Err(err) = crate::database::repositories::upsert_worker_status(
                conn,
                "worker_system",
                "idle",
                None,
            ) {
                tracing::warn!(
                    target: "runtime",
                    error = %err,
                    "Worker status coordination record failed"
                );
            }
        }

        let maintenance_results = self.maintenance_scheduler.run_maintenance(db);
        match maintenance_results {
            Ok(results) => {
                for result in &results {
                    tracing::info!(
                        target: "runtime",
                        task = %result.task_type,
                        success = result.success,
                        records = result.records_affected,
                        duration_ms = result.duration_ms,
                        "Maintenance task executed"
                    );
                }
            }
            Err(e) => {
                tracing::error!(target: "runtime", "Maintenance failed: {e}");
            }
        }

        results
    }

    /// Stop all workers by clearing pending tasks.
    pub fn stop_workers(&mut self) {
        self.health_worker.stop();
        self.model_unloader_worker.stop();
        self.supervisor.clear_tasks();
        self.refresh_queue_depths();
    }

    /// Record the live worker-system queue depths for the health monitor
    /// (Chapter 31 "Queue sizes"). Called from every mutation point so the
    /// health thread always reports real queue state.
    fn refresh_queue_depths(&mut self) {
        let pending = self.supervisor.pending_tasks().len();
        let running = self.supervisor.running_tasks().len();
        let queued = self.task_queue.len();
        self.health_worker
            .set_queue_depths(pending, running, queued);
    }

    /// Check health of all workers.
    pub fn check_health(&self) -> std::collections::HashMap<String, WorkerStatus> {
        let mut health = std::collections::HashMap::new();
        for task in self.supervisor.pending_tasks() {
            health.insert(task.task_id.clone(), WorkerStatus::Idle);
        }
        for task in self.supervisor.running_tasks() {
            health.insert(task.task_id.clone(), WorkerStatus::Running);
        }
        health
    }

    /// Run autonomous memory promotion and consolidation cycle.
    /// Per Architecture §17: memory promotion and consolidation SHALL run autonomously.
    /// This wires MemoryHierarchy::promote_record() (via MemoryEngine::restructure)
    /// into the background worker system so promotion runs without external input.
    pub fn run_memory_maintenance(&self, engine: &crate::memory::MemoryEngine) {
        // Run full restructuring: promote high-confidence records, compress similar
        // memories, apply forgetting policy.
        let promoted = engine.restructure();
        tracing::info!(
            target: "runtime",
            promoted_count = promoted,
            "Memory promotion cycle completed"
        );

        // Apply confidence decay.
        engine.decay_confidence(0.01);

        // Apply additional forgetting policy.
        let forgotten = engine.apply_forgetting();
        tracing::info!(
            target: "runtime",
            forgotten_count = forgotten.len(),
            "Memory forgetting cycle completed"
        );

        tracing::info!(
            target: "runtime",
            "Autonomous memory promotion and consolidation cycle finished"
        );
    }
}

/// Run autonomous memory promotion and consolidation cycle.
/// Per Architecture §17: memory promotion and consolidation SHALL run autonomously.
/// Standalone entry point for callers that do not have a BackgroundWorkerSystem.
pub fn run_memory_maintenance_cycle(engine: &crate::memory::MemoryEngine) {
    let promoted = engine.restructure();
    tracing::info!(
        target: "runtime",
        promoted_count = promoted,
        "Memory promotion cycle completed"
    );

    engine.decay_confidence(0.01);

    let forgotten = engine.apply_forgetting();
    tracing::info!(
        target: "runtime",
        forgotten_count = forgotten.len(),
        "Memory forgetting cycle completed"
    );

    tracing::info!(
        target: "runtime",
        "Autonomous memory promotion and consolidation cycle finished"
    );
}
