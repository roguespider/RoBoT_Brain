//! Health Worker — Continuous health monitor (Architecture Chapter 31
//! "Health Monitoring", Chapter 23 background workers).
//!
//! Chapter 31 requires deployment to continuously monitor: Database status,
//! AI Runtime, Model health, Plugin health, Memory usage, CPU usage, GPU
//! usage, Queue sizes, Thread utilization, Disk space — with health data
//! feeding the diagnostics subsystem.
//!
//! The worker runs on a dedicated OS thread started from
//! [`BackgroundWorkerSystem::start_workers`](crate::workers::BackgroundWorkerSystem::start_workers)
//! during bootstrap, so cycles accumulate on an idle server without user
//! activity. Each cycle:
//!
//! - runs [`run_all_checks`] (CPU, memory, disk, network, process, GPU,
//!   threads) and persists every [`CheckResult`] via
//!   [`insert_health_report`](crate::database::queries::diagnostics::insert_health_report);
//! - probes database reachability and persists the `database` component row;
//! - persists numeric signals as `metrics` rows via
//!   [`insert_metric`](crate::database::queries::diagnostics::insert_metric);
//! - persists the Chapter 31 signals that have no live telemetry source
//!   today (AI Runtime, Model health, Plugin health) as honest
//!   `unavailable` rows — never fabricated values;
//! - writes one deployment/health event to the architecture trace tables
//!   (`architecture_traces` + `trace_events`) via
//!   [`record_health_trace`](crate::common::principles::trace::record_health_trace).
//!
//! GPU detection reuses the existing hardware probe suite
//! (src/scheduler/cooboploop/hardware/probes.rs, `detect_gpu_model`) through
//! the process-wide TTL-cached [`DefaultHardwareAdapter`] path; probe logic
//! is not duplicated here.
//!
//! Signal coverage (Chapter 31 list -> real source):
//!
//! | Signal            | Source                                                        |
//! |-------------------|---------------------------------------------------------------|
//! | Database status   | live probe query (`SELECT COUNT(*)`) each cycle               |
//! | Memory usage      | `get_memory_info` (procfs / sysctl; 0 on Windows)             |
//! | CPU usage         | `get_cpu_info` (load average is Linux/macOS-only today)        |
//! | GPU usage         | hardware probe GPU model detection; utilization has no live     |
//! |                   | source today and is reported as unavailable                     |
//! | Queue sizes       | live worker-system depths (supervisor pending/running, task     |
//! |                   | queue) bridged via [`HealthWorker::set_queue_depths`]          |
//! | Thread utilization| `get_thread_count` availability proxy (reported transparently) |
//! | Disk space        | `get_disk_info`                                                |
//! | AI Runtime        | no live source today -> honest `unavailable` row                |
//! | Model health      | no live source today -> honest `unavailable` row                |
//! | Plugin health     | no live source today -> honest `unavailable` row                |

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::common::principles::trace::record_health_trace;
use crate::database::queries::diagnostics::{insert_health_report, insert_metric};
use crate::database::sqlite::SqliteDatabase;
use crate::diagnostics::health::{
    get_cpu_info, get_disk_info, get_memory_info, get_process_info, run_all_checks,
};

/// Default interval between health cycles (seconds).
///
/// Chapter 31 requires *continuous* monitoring. 60 seconds detects
/// degradation within a minute while keeping the per-cycle cost negligible
/// (one TTL-cached hardware profile plus SQLite writes).
/// [`MaintenanceScheduler`](crate::workers::MaintenanceScheduler) uses 3600
/// seconds because maintenance tasks are heavy; health monitoring is light
/// and must accumulate rows on an idle server.
const DEFAULT_INTERVAL_SECS: u64 = 60;

/// Stop-flag polling granularity (seconds): the loop sleeps in slices no
/// longer than this so [`HealthWorker::stop`] takes effect within ~1 second
/// instead of waiting for a full interval.
const STOP_POLL_SECS: u64 = 1;

/// Shared trace id for all continuous health monitor events, so a monitoring
/// sequence can be audited as one stream in `architecture_trace` (the health
/// analogue of the `deployment-lifecycle` trace id).
const HEALTH_TRACE_ID: &str = "health-monitor";

/// Chapter 31 signals that have no live telemetry source connected today.
/// Each cycle these are persisted as honest `unavailable` rows — never
/// fabricated values. When a real source is wired in, the signal moves to a
/// real check.
const UNAVAILABLE_SIGNALS: [&str; 3] = ["ai_runtime", "model_health", "plugin_health"];

/// Live queue depths of the background worker system (Chapter 31 "Queue
/// sizes"), shared between the worker system (writer: [`BackgroundWorkerSystem`]
/// mutation points) and the health monitor thread (reader: each cycle).
#[derive(Debug, Clone, Copy, Default)]
struct WorkerQueueDepths {
    /// Pending supervisor tasks.
    pending: usize,
    /// Running supervisor tasks.
    running: usize,
    /// Queued background tasks not yet processed.
    queued: usize,
}

/// Continuous health monitor worker (Architecture Chapter 31).
///
/// Owns the stop flag, the queue-depth bridge, and the loop thread handle.
/// Cloning shares the stop flag and queue depths (the clone does not own a
/// thread handle); [`Default`] yields a fresh stopped worker.
#[derive(Debug)]
pub struct HealthWorker {
    /// Whether the worker is enabled.
    pub enabled: bool,
    /// Current priority.
    pub priority: String,
    /// Seconds between health cycles.
    interval_secs: u64,
    /// Set by [`HealthWorker::stop`]; observed by the loop thread.
    stop_flag: Arc<AtomicBool>,
    /// Queue depths observed by the worker system.
    queue_depths: Arc<Mutex<WorkerQueueDepths>>,
    /// Handle of the loop thread, joined by [`HealthWorker::stop`].
    join_handle: Option<JoinHandle<()>>,
}

impl Default for HealthWorker {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for HealthWorker {
    fn clone(&self) -> Self {
        Self {
            enabled: self.enabled,
            priority: self.priority.clone(),
            interval_secs: self.interval_secs,
            stop_flag: Arc::clone(&self.stop_flag),
            queue_depths: Arc::clone(&self.queue_depths),
            join_handle: None,
        }
    }
}

impl HealthWorker {
    /// Create a new health worker with the default interval, enabled, and a
    /// fresh stop flag / queue-depth bridge.
    pub fn new() -> Self {
        Self {
            enabled: true,
            priority: "low".to_string(),
            interval_secs: DEFAULT_INTERVAL_SECS,
            stop_flag: Arc::new(AtomicBool::new(false)),
            queue_depths: Arc::new(Mutex::new(WorkerQueueDepths::default())),
            join_handle: None,
        }
    }

    /// Record the live queue depths of the worker system (Chapter 31 "Queue
    /// sizes"). Called from the [`BackgroundWorkerSystem`] mutation points so
    /// the health thread always reports real queue state.
    pub fn set_queue_depths(&self, pending: usize, running: usize, queued: usize) {
        let depths = WorkerQueueDepths {
            pending,
            running,
            queued,
        };
        match self.queue_depths.lock() {
            Ok(mut guard) => *guard = depths,
            Err(poisoned) => *poisoned.into_inner() = depths,
        }
    }

    /// Start the continuous monitor on a dedicated OS thread.
    ///
    /// Called from [`BackgroundWorkerSystem::start_workers`] during
    /// bootstrap (Architecture §23.7). The first cycle runs immediately;
    /// subsequent cycles run every `interval_secs` seconds without requiring
    /// user activity.
    pub fn start(&mut self, db: &SqliteDatabase) {
        let db = db.clone();
        let stop_flag = Arc::clone(&self.stop_flag);
        let queue_depths = Arc::clone(&self.queue_depths);
        let interval_secs = self.interval_secs;

        let spawned = std::thread::Builder::new()
            .name("health-worker".to_string())
            .spawn(move || run_health_loop(db, stop_flag, queue_depths, interval_secs));

        match spawned {
            Ok(handle) => {
                self.join_handle = Some(handle);
                tracing::info!(
                    target: "runtime",
                    interval_secs,
                    "Health worker thread spawned"
                );
            }
            Err(error) => {
                tracing::error!(
                    target: "runtime",
                    "Health worker thread spawn failed; continuous health monitoring inactive: {error}"
                );
            }
        }
    }

    /// Signal the loop thread to stop and wait for it to exit, so no health
    /// write races the shutdown checkpoint.
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.join_handle.take() {
            match handle.join() {
                Ok(()) => tracing::info!(target: "runtime", "Health worker thread stopped"),
                Err(payload) => {
                    let message = format!("{payload:?}");
                    tracing::warn!(
                        target: "runtime",
                        "Health worker thread exited abnormally: {message}"
                    );
                }
            }
        }
    }
}

/// The continuous health loop: runs one cycle immediately, then one per
/// interval until the stop flag is set. Sleeps in short slices so
/// [`HealthWorker::stop`] takes effect within ~1 second.
fn run_health_loop(
    db: SqliteDatabase,
    stop_flag: Arc<AtomicBool>,
    queue_depths: Arc<Mutex<WorkerQueueDepths>>,
    interval_secs: u64,
) {
    tracing::info!(
        target: "runtime",
        interval_secs,
        "Health worker loop started"
    );

    loop {
        if stop_flag.load(Ordering::SeqCst) {
            break;
        }
        run_single_cycle(&db, &queue_depths);

        let mut slept_secs = 0;
        while slept_secs < interval_secs {
            if stop_flag.load(Ordering::SeqCst) {
                tracing::info!(target: "runtime", "Health worker loop stopped");
                return;
            }
            let slice = STOP_POLL_SECS.min(interval_secs - slept_secs);
            std::thread::sleep(Duration::from_secs(slice));
            slept_secs += slice;
        }
    }

    tracing::info!(target: "runtime", "Health worker loop stopped");
}

/// Execute one health cycle: run all system checks, persist health report
/// rows, the database status signal, the honest unavailable signals, numeric
/// metrics, and one `architecture_trace` deployment/health event.
fn run_single_cycle(db: &SqliteDatabase, queue_depths: &Mutex<WorkerQueueDepths>) {
    let cycle_start = Instant::now();

    let conn = match db.connection() {
        Ok(conn) => conn,
        Err(error) => {
            // The database-status signal itself cannot be persisted while the
            // database is unreachable; the error log is the honest report.
            tracing::error!(
                target: "runtime",
                "Health worker: database connection failed; cycle not persisted: {error}"
            );
            return;
        }
    };

    // Chapter 31 signals with live sources: CPU, memory, disk, network,
    // process, GPU, thread utilization (run_all_checks).
    let report = run_all_checks();
    let mut health_rows = 0usize;
    let mut health_write_failures = 0usize;

    for check in &report.checks {
        if persist_health_row(
            &conn,
            check.check.name(),
            check.status.label(),
            &check.details,
        ) {
            health_rows += 1;
        } else {
            health_write_failures += 1;
        }
    }

    // Aggregate system row: overall status plus cycle bookkeeping.
    let overall = report.overall_status.label();
    let aggregate_description = format!(
        "checks={} rows_persisted={} write_failures={} duration_ms={:.1}",
        report.checks.len(),
        health_rows,
        health_write_failures,
        cycle_start.elapsed().as_secs_f64() * 1000.0,
    );
    if persist_health_row(&conn, "system", overall, &aggregate_description) {
        health_rows += 1;
    } else {
        health_write_failures += 1;
    }

    // Chapter 31 "Database status": a live probe query each cycle.
    let probe: Result<i64, rusqlite::Error> =
        conn.query_row("SELECT COUNT(*) FROM health_reports", [], |row| row.get(0));
    let (db_status, db_description) = match probe {
        Ok(row_count) => (
            "healthy",
            format!("probe query succeeded; health_reports rows={row_count}"),
        ),
        Err(error) => {
            tracing::warn!(
                target: "runtime",
                "Health worker: database status probe failed: {error}"
            );
            ("unhealthy", format!("probe query failed: {error}"))
        }
    };
    if persist_health_row(&conn, "database", db_status, &db_description) {
        health_rows += 1;
    } else {
        health_write_failures += 1;
    }

    // Chapter 31 signals with no live telemetry source today: reported as
    // "unavailable", never fabricated.
    for signal in UNAVAILABLE_SIGNALS {
        let description = "no live telemetry source is connected to this signal today; reported as unavailable, never fabricated";
        if persist_health_row(&conn, signal, "unavailable", description) {
            health_rows += 1;
        } else {
            health_write_failures += 1;
        }
    }

    // Numeric signals -> metrics table (unique metric ids, so rows accumulate).
    let cpu = get_cpu_info();
    let memory = get_memory_info();
    let disk = get_disk_info();
    let process = get_process_info();
    let depths = read_queue_depths(queue_depths);

    let thread_utilization_pct = if cpu.core_count > 0 {
        (process.thread_count as f64 / cpu.core_count as f64) * 100.0
    } else {
        0.0
    };

    let signals: [(&str, f64, &str); 9] = [
        ("memory_usage_pct", memory.usage_pct, "percent"),
        ("disk_usage_pct", disk.usage_pct, "percent"),
        ("cpu_load_average", cpu.load_average, "load"),
        ("cpu_core_count", cpu.core_count as f64, "count"),
        ("thread_count", process.thread_count as f64, "count"),
        ("thread_utilization_pct", thread_utilization_pct, "percent"),
        ("queue_pending", depths.pending as f64, "count"),
        ("queue_running", depths.running as f64, "count"),
        ("queue_queued", depths.queued as f64, "count"),
    ];

    let mut metric_rows = 0usize;
    let mut metric_write_failures = 0usize;
    for (name, value, unit) in signals {
        if persist_metric_row(&conn, name, value, unit) {
            metric_rows += 1;
        } else {
            metric_write_failures += 1;
        }
    }

    // Deployment/health event -> architecture_trace (Chapter 31 audit).
    let trace_data_flow = format!(
        "overall={overall} health_rows={health_rows} health_write_failures={health_write_failures} metric_rows={metric_rows} metric_write_failures={metric_write_failures} queue_pending={} queue_running={} queue_queued={} thread_utilization_pct={thread_utilization_pct:.1} duration_ms={:.1}",
        depths.pending,
        depths.running,
        depths.queued,
        cycle_start.elapsed().as_secs_f64() * 1000.0,
    );
    if let Err(error) = record_health_trace(
        db,
        "health_monitor.cycle",
        &trace_data_flow,
        HEALTH_TRACE_ID,
    ) {
        tracing::warn!(
            target: "runtime",
            "Health worker: architecture_trace write failed: {error}"
        );
    }

    tracing::info!(
        target: "runtime",
        overall_status = overall,
        health_rows,
        health_write_failures,
        metric_rows,
        metric_write_failures,
        duration_ms = cycle_start.elapsed().as_millis() as u64,
        "Health cycle completed"
    );
}

/// Insert one `health_reports` row, logging (not propagating) failures so a
/// single bad row never aborts the cycle. Returns whether the row was
/// persisted.
fn persist_health_row(
    conn: &rusqlite::Connection,
    component: &str,
    status: &str,
    description: &str,
) -> bool {
    let report_id = uuid::Uuid::new_v4().to_string();
    match insert_health_report(conn, &report_id, component, status, description) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(
                target: "runtime",
                component,
                "Health worker: health_reports insert failed: {error}"
            );
            false
        }
    }
}

/// Insert one `metrics` row, logging (not propagating) failures. Returns
/// whether the row was persisted.
fn persist_metric_row(conn: &rusqlite::Connection, name: &str, value: f64, unit: &str) -> bool {
    let metric_id = uuid::Uuid::new_v4().to_string();
    match insert_metric(conn, &metric_id, name, value, unit) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(
                target: "runtime",
                metric = name,
                "Health worker: metrics insert failed: {error}"
            );
            false
        }
    }
}

/// Read the shared queue depths, tolerating a poisoned lock (the depths are
/// plain counters; poison cannot corrupt them).
fn read_queue_depths(queue_depths: &Mutex<WorkerQueueDepths>) -> WorkerQueueDepths {
    match queue_depths.lock() {
        Ok(guard) => *guard,
        Err(poisoned) => *poisoned.into_inner(),
    }
}
