//! Execution Scheduler — Per Architecture Chapter 3X (AI Runtime).
//!
//! Schedules model executions across available resources with priority-based
//! queue management.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Execution priority levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// Lowest priority — background/deferred work.
    Low,
    /// Standard priority — normal inference requests.
    Normal,
    /// High priority — time-sensitive inference.
    High,
    /// Highest priority — critical/urgent requests.
    Critical,
}

impl std::fmt::Display for Priority {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Low => write!(f, "LOW"),
            Self::Normal => write!(f, "NORMAL"),
            Self::High => write!(f, "HIGH"),
            Self::Critical => write!(f, "CRITICAL"),
        }
    }
}

/// A pending execution job in the scheduler queue.
#[derive(Debug, Clone)]
pub struct ExecutionJob {
    /// Unique job identifier.
    pub id: String,
    /// Execution priority.
    pub priority: Priority,
    /// Target model identifier.
    pub model_id: String,
    /// Input data for the execution.
    pub input: String,
    /// Optional callback identifier for notification.
    pub callback: Option<String>,
}

/// Execution Scheduler — manages a priority queue of model execution jobs.
pub struct ExecutionScheduler {
    /// Priority queue of pending jobs, ordered by priority (highest first).
    priority_queue: Mutex<VecDeque<ExecutionJob>>,
    /// Number of jobs currently being executed.
    active_count: AtomicUsize,
    /// Total number of jobs completed.
    completed_count: AtomicU32,
    /// Monotonically increasing counter for generating unique job IDs.
    job_id_counter: AtomicU32,
}

use std::sync::Mutex;

impl ExecutionScheduler {
    /// Create a new execution scheduler with an empty queue.
    pub fn new() -> Self {
        Self {
            priority_queue: Mutex::new(VecDeque::new()),
            active_count: AtomicUsize::new(0),
            completed_count: AtomicU32::new(0),
            job_id_counter: AtomicU32::new(0),
        }
    }

    /// Schedule a model execution job.
    ///
    /// Assigns a priority and unique ID, then inserts the job into the
    /// priority queue. Jobs are ordered by priority: Critical > High > Normal > Low.
    pub fn schedule(
        &self,
        model_id: &str,
        priority: Priority,
        input: &str,
    ) -> Result<String, String> {
        if model_id.trim().is_empty() {
            return Err("model_id cannot be empty".to_string());
        }

        let job_id = format!("job_{}", self.job_id_counter.fetch_add(1, Ordering::SeqCst));

        let job = ExecutionJob {
            id: job_id.clone(),
            priority,
            model_id: model_id.to_string(),
            input: input.to_string(),
            callback: None,
        };

        let mut queue = self
            .priority_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        // Insert in priority order: find the correct position
        let insert_pos = queue
            .iter()
            .position(|existing| existing.priority < priority)
            .unwrap_or(queue.len());

        queue.insert(insert_pos, job);

        tracing::info!(
            job_id = job_id,
            model = model_id,
            priority = %priority,
            queue_size = queue.len(),
            "Job scheduled"
        );

        Ok(job_id)
    }

    /// Cancel a scheduled job by ID.
    ///
    /// Removes the job from the queue if it exists. Returns Ok(()) on success
    /// or Err if the job was not found.
    pub fn cancel(&self, job_id: &str) -> Result<(), String> {
        let mut queue = self
            .priority_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        let pos = queue.iter().position(|job| job.id == job_id);

        match pos {
            Some(index) => {
                queue.remove(index);
                tracing::info!(job_id = job_id, "Job cancelled");
                Ok(())
            }
            None => Err(format!("job '{job_id}' not found in queue")),
        }
    }

    /// Get the current scheduler status.
    pub fn get_status(&self) -> SchedulerStatus {
        let queue = self
            .priority_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        SchedulerStatus {
            queue_length: queue.len(),
            active_executions: self.active_count.load(Ordering::SeqCst),
            completed_jobs: self.completed_count.load(Ordering::SeqCst),
        }
    }

    /// Process the highest-priority job from the queue.
    ///
    /// Returns the next ExecutionJob if one exists, or None if the queue is empty.
    /// Increments the active count when a job is dequeued.
    pub fn process_next(&self) -> Option<ExecutionJob> {
        let mut queue = self
            .priority_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        match queue.pop_front() {
            Some(job) => {
                self.active_count.fetch_add(1, Ordering::SeqCst);
                tracing::info!(
                    job_id = job.id,
                    model = job.model_id,
                    priority = %job.priority,
                    "Processing next job"
                );
                Some(job)
            }
            None => None,
        }
    }

    /// Mark a job as completed.
    ///
    /// Decrements the active count and increments the completed counter.
    pub fn complete_job(&self) {
        self.active_count.fetch_sub(1, Ordering::SeqCst);
        self.completed_count.fetch_add(1, Ordering::SeqCst);
    }

    /// Get the number of jobs currently in the queue.
    pub fn queue_length(&self) -> usize {
        let queue = self
            .priority_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        queue.len()
    }

    /// Get the number of currently active (in-flight) executions.
    pub fn active_count(&self) -> usize {
        self.active_count.load(Ordering::SeqCst)
    }

    /// Get the total number of completed jobs.
    pub fn completed_count(&self) -> u32 {
        self.completed_count.load(Ordering::SeqCst)
    }
}

/// Status information about the execution scheduler.
#[derive(Debug, Clone)]
pub struct SchedulerStatus {
    /// Number of jobs waiting in the queue.
    pub queue_length: usize,
    /// Number of jobs currently being executed.
    pub active_executions: usize,
    /// Total number of jobs completed.
    pub completed_jobs: u32,
}

impl Default for ExecutionScheduler {
    fn default() -> Self {
        Self::new()
    }
}
