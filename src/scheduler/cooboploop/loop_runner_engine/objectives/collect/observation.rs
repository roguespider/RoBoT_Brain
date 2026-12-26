//! Environment observation for the CoObOpLoop cycle.

use crate::scheduler::cooboploop::loop_runner_engine::{LoopRunner, LoopStage};

/// Observe current system state before collecting objectives.
///
/// Fix 14: Populates a per-cycle environment snapshot (queue depth, capability
/// summary, experience count, opportunity count, hardware profile + last-change
/// count, knowledge count, strategic objectives) stored on the runner for
/// downstream stages and surfaced by cooboploop_get_loop_status.
pub fn observe_state(runner: &mut LoopRunner) -> Result<(), String> {
    runner.current_stage = LoopStage::ObserveState;

    let queue_depth = runner.queue_guard().len();
    let capability_count = runner
        .capability_registry
        .lock()
        .map(|g| g.list().len())
        .unwrap_or(0);
    // One poison-tolerant lock yields the whole hardware block: availability,
    // profile fields, and the last-change count (Fix 14).
    let (hardware_available, cpu_cores, memory_total_mb, gpu_present, last_hardware_change_count) =
        runner
            .hardware_discovery
            .lock()
            .map(|d| {
                let profile = d.detect();
                (
                    profile.is_some(),
                    profile.as_ref().map(|p| p.cpu_cores).unwrap_or(0),
                    profile.as_ref().map(|p| p.memory_total_mb).unwrap_or(0),
                    profile
                        .as_ref()
                        .map(|p| p.gpu_model.is_some())
                        .unwrap_or(false),
                    d.last_change_count(),
                )
            })
            .unwrap_or((false, 0, 0, false, 0));
    let experience_count = match runner.experience_database.as_ref() {
        Some(database) => match database.connection() {
            Ok(conn) => match crate::database::queries::count_experiences(&conn) {
                Ok(count) => count,
                Err(error) => {
                    tracing::warn!("observe_state: failed to count experiences: {error}");
                    0
                }
            },
            Err(error) => {
                tracing::warn!("observe_state: failed to open experience database: {error}");
                0
            }
        },
        None => 0,
    };
    let opportunity_count = match runner.opportunity_store.as_ref() {
        Some(store) => {
            let guard = store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match guard.load_pending() {
                Ok(items) => items.len(),
                Err(error) => {
                    tracing::warn!("observe_state: failed to load pending opportunities: {error}");
                    0
                }
            }
        }
        None => 0,
    };
    let knowledge_count = runner.knowledge_store().get_all().len();
    let strategic_objective_count = runner
        .strategic_registry
        .lock()
        .map(|g| g.list().len())
        .unwrap_or(0);

    runner.observation_snapshot = Some(
        crate::scheduler::cooboploop::loop_runner_engine::CycleObservation {
            queue_depth,
            capability_count,
            experience_count,
            opportunity_count,
            hardware_available,
            cpu_cores,
            memory_total_mb,
            gpu_present,
            last_hardware_change_count,
            knowledge_count,
            strategic_objective_count,
            observed_at: chrono::Utc::now(),
        },
    );

    tracing::debug!(
        "observe_state: queue={}, capabilities={}, experiences={}, opportunities={}, hardware={}, cpu_cores={}, memory_mb={}, gpu={}, hw_changes={}, knowledge={}, strategic={}",
        queue_depth,
        capability_count,
        experience_count,
        opportunity_count,
        hardware_available,
        cpu_cores,
        memory_total_mb,
        gpu_present,
        last_hardware_change_count,
        knowledge_count,
        strategic_objective_count
    );
    Ok(())
}
