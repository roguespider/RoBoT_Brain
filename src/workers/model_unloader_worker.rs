//! Model Unloader Worker - Idle-model release (Architecture Chapter 31
//! "Resource Management": "Model idle timeout").
//!
//! Chapter 31 requires deployment to configure a model idle timeout; this
//! worker periodically releases models that have been idle longer than
//! `Config::model_idle_timeout_secs`. The cycle period equals the timeout,
//! so the worst-case unload latency is about twice the configured timeout.
//!
//! Honest state today: there is no live model state at runtime. The AI
//! runtime (Candle) is built last per AGENTS.md, and
//! `crate::deployment::runtime_validation` documents that `ModelRegistry`
//! has no production instance at startup. Each cycle therefore honestly
//! reports "no models registered" - the same pattern the health worker uses
//! for signals with no live source ([`HealthWorker`](crate::workers::HealthWorker)
//! `UNAVAILABLE_SIGNALS`). Unload events are never fabricated.
//!
//! Wiring for the future: the worker is started from
//! [`BackgroundWorkerSystem::start_workers`] and stopped from
//! [`BackgroundWorkerSystem::stop_workers`] like every other worker. When
//! the model layer lands (PLAN.md Ch31 fix 10 wires ModelManager +
//! ModelLifecycle into the app), its load/inference paths call
//! [`ModelUnloaderWorker::record_model_activity`]; the cycle then unloads
//! (releases from idle tracking) every entry idle beyond the timeout.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Stop-flag polling granularity (seconds): the loop sleeps in slices no
/// longer than this so [`ModelUnloaderWorker::stop`] takes effect within
/// ~1 second instead of waiting for a full interval.
const STOP_POLL_SECS: u64 = 1;

/// Idle-model unloader worker (Architecture Chapter 31 "Resource
/// Management").
///
/// Owns the stop flag, the model activity map, and the loop thread handle.
/// Cloning shares the stop flag and the activity map (the clone does not own
/// a thread handle); [`Default`] yields a fresh stopped worker.
#[derive(Debug)]
pub struct ModelUnloaderWorker {
    /// Whether the worker is enabled.
    pub enabled: bool,
    /// Current priority label applied on configuration hot reload.
    pub priority: String,
    /// Seconds of model inactivity before a model is unloaded; also the
    /// cycle period. Raised to at least 1 so the loop never busy-spins even
    /// if validation was bypassed.
    idle_timeout_secs: u64,
    /// Set by [`ModelUnloaderWorker::stop`]; observed by the loop thread.
    stop_flag: Arc<AtomicBool>,
    /// Last-activity timestamp per model name (the feed point for the model
    /// layer; empty today - see module docs).
    activity: Arc<Mutex<HashMap<String, Instant>>>,
    /// Handle of the loop thread, joined by [`ModelUnloaderWorker::stop`].
    join_handle: Option<JoinHandle<()>>,
}

impl Default for ModelUnloaderWorker {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for ModelUnloaderWorker {
    fn clone(&self) -> Self {
        Self {
            enabled: self.enabled,
            priority: self.priority.clone(),
            idle_timeout_secs: self.idle_timeout_secs,
            stop_flag: Arc::clone(&self.stop_flag),
            activity: Arc::clone(&self.activity),
            join_handle: None,
        }
    }
}

impl ModelUnloaderWorker {
    /// Create a new idle-model unloader worker.
    ///
    /// The idle timeout (and cycle period) comes from
    /// [`crate::config::Config::model_idle_timeout_secs`] via the external
    /// configuration, following the same construction path as
    /// [`HealthWorker`](crate::workers::HealthWorker).
    pub fn new() -> Self {
        let idle_timeout_secs =
            crate::config::load_config(crate::config::RuntimeProfile::default())
                .model_idle_timeout_secs
                .max(1);
        Self {
            enabled: true,
            priority: "low".to_string(),
            idle_timeout_secs,
            stop_flag: Arc::new(AtomicBool::new(false)),
            activity: Arc::new(Mutex::new(HashMap::new())),
            join_handle: None,
        }
    }

    /// Record that a model was loaded or used, resetting its idle clock.
    ///
    /// This is the feed point for the model layer: when real model state
    /// lands (PLAN.md Ch31 fix 10), every load/inference call records
    /// activity here and the unloader cycle releases entries idle beyond
    /// `Config::model_idle_timeout_secs`. Today no model layer exists at
    /// runtime, so the map stays empty and each cycle honestly reports "no
    /// models registered" (see module docs).
    pub fn record_model_activity(&self, model_name: &str) {
        let now = Instant::now();
        match self.activity.lock() {
            Ok(mut activity) => {
                activity.insert(model_name.to_string(), now);
            }
            Err(poisoned) => {
                poisoned.into_inner().insert(model_name.to_string(), now);
            }
        }
        tracing::debug!(
            target: "runtime",
            model = model_name,
            "Model activity recorded for idle tracking"
        );
    }

    /// Start the idle-model unloader on a dedicated OS thread.
    ///
    /// Called from [`BackgroundWorkerSystem::start_workers`] during
    /// bootstrap (Architecture Chapter 23 / Chapter 31 resource management).
    /// The first cycle runs immediately; subsequent cycles run every
    /// `idle_timeout_secs` seconds without requiring user activity.
    pub fn start(&mut self) {
        let stop_flag = Arc::clone(&self.stop_flag);
        let activity = Arc::clone(&self.activity);
        let idle_timeout_secs = self.idle_timeout_secs;

        let spawned = std::thread::Builder::new()
            .name("model-unloader".to_string())
            .spawn(move || run_unload_loop(stop_flag, activity, idle_timeout_secs));

        match spawned {
            Ok(handle) => {
                self.join_handle = Some(handle);
                tracing::info!(
                    target: "runtime",
                    idle_timeout_secs,
                    "Model unloader worker thread spawned"
                );
            }
            Err(error) => {
                tracing::error!(
                    target: "runtime",
                    "Model unloader worker thread spawn failed; idle-model unloading inactive: {error}"
                );
            }
        }
    }

    /// Signal the loop thread to stop and wait for it to exit, so no unload
    /// races the shutdown checkpoint.
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.join_handle.take() {
            match handle.join() {
                Ok(()) => tracing::info!(target: "runtime", "Model unloader worker thread stopped"),
                Err(payload) => {
                    let message = format!("{payload:?}");
                    tracing::warn!(
                        target: "runtime",
                        "Model unloader worker thread exited abnormally: {message}"
                    );
                }
            }
        }
    }
}

/// The idle-model unloader loop: runs one cycle immediately, then one per
/// interval until the stop flag is set. Sleeps in short slices so
/// [`ModelUnloaderWorker::stop`] takes effect within ~1 second.
fn run_unload_loop(
    stop_flag: Arc<AtomicBool>,
    activity: Arc<Mutex<HashMap<String, Instant>>>,
    idle_timeout_secs: u64,
) {
    tracing::info!(
        target: "runtime",
        idle_timeout_secs,
        "Model unloader worker loop started"
    );

    loop {
        if stop_flag.load(Ordering::SeqCst) {
            break;
        }
        run_unload_cycle(&activity, idle_timeout_secs);

        let mut slept_secs = 0;
        while slept_secs < idle_timeout_secs {
            if stop_flag.load(Ordering::SeqCst) {
                tracing::info!(target: "runtime", "Model unloader worker loop stopped");
                return;
            }
            let slice = STOP_POLL_SECS.min(idle_timeout_secs - slept_secs);
            std::thread::sleep(Duration::from_secs(slice));
            slept_secs += slice;
        }
    }

    tracing::info!(target: "runtime", "Model unloader worker loop stopped");
}

/// Execute one unload cycle: release every model whose last activity is
/// older than the idle timeout. With no activity recorded (today: no model
/// layer at runtime), the cycle honestly reports "no models registered" -
/// never a fabricated unload event.
fn run_unload_cycle(activity: &Mutex<HashMap<String, Instant>>, idle_timeout_secs: u64) {
    let idle_limit = Duration::from_secs(idle_timeout_secs);
    let now = Instant::now();
    let remaining_models = {
        let mut guard = match activity.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let idle_models: Vec<(String, Duration)> = guard
            .iter()
            .filter_map(|(name, last_activity)| {
                let idle_for = now.duration_since(*last_activity);
                (idle_for > idle_limit).then_some((name.clone(), idle_for))
            })
            .collect();
        for (name, idle_for) in idle_models {
            tracing::info!(
                target: "runtime",
                model = %name,
                idle_secs = idle_for.as_secs(),
                idle_timeout_secs,
                "Model unloaded: idle beyond model_idle_timeout_secs"
            );
            guard.remove(&name);
        }
        guard.len()
    };
    if remaining_models == 0 {
        tracing::debug!(
            target: "runtime",
            "Model unloader cycle: no models registered; nothing to unload"
        );
    }
}
