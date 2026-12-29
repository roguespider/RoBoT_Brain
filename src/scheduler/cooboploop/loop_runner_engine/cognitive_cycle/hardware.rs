//! Hardware adaptation — hardware-adaptive capability assessment.
//!
//! Split out of the original `cognitive_cycle.rs` (LARGE_FILE_REFACTOR.md):
//! detects the hardware profile, persists it, selects the runtime tier,
//! updates the capability registry, and enqueues hardware_adaptation
//! objectives plus a hardware-upgrade research objective when the profile
//! is inadequate.

use crate::scheduler::cooboploop::loop_runner_engine::LoopRunner;
use crate::scheduler::cooboploop::queue::{AgentGoal, GoalStatus};
use crate::scheduler::cooboploop::sources::ObjectiveSource;

impl LoopRunner {
    /// Hardware-adaptive capability assessment (Section 12 / Section 22).
    pub(crate) fn adapt_to_hardware(&mut self) {
        if let Ok(discovery) = self.hardware_discovery.lock() {
            if let Some(profile) = discovery.detect() {
                tracing::debug!(
                    "Hardware profile: {} cores, {}MB RAM",
                    profile.cpu_cores,
                    profile.memory_available_mb
                );
                // Persist hardware profile to DB via HardwareRegistry.
                if let Some(ref reg) = self.hardware_registry {
                    let mut guard = match reg.lock() {
                        Ok(g) => g,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    if let Err(e) = guard.update(&profile) {
                        tracing::warn!("Failed to persist hardware profile: {e}");
                    }
                    // G7 (§12 stages 4-5): record the runtime-tier selection
                    // decision on the shared registry so it is persisted and
                    // observable via cooboploop_get_hardware_profile instead
                    // of living only in trace logs.
                    let tier =
                        crate::scheduler::cooboploop::hardware::derive_runtime_tier(&profile);
                    guard.set_runtime_tier(tier);
                    tracing::info!(target: "runtime_selection", "Runtime tier selected: {tier}");
                }
                let mut hw_guard = match self.capability_registry.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                hw_guard.update_from_hardware_profile(&profile);

                // Fix 11: Hardware-aware runtime selection (§12 stages 4-5).
                // Use supported_runtimes, available_compute_units, and
                // current_utilization_percent to make a runtime/model decision.
                if !profile.supported_runtimes.is_empty() {
                    let compute_pressure = profile.current_utilization_percent / 100.0;
                    let has_gpu = profile.gpu_model.is_some();
                    let compute_units = profile.available_compute_units;
                    tracing::info!(
                        target: "runtime_selection",
                        "Hardware profile: compute_units={compute_units:.1}, \
                         utilization={:.0}%, gpu={has_gpu}, \
                         supported_runtimes={:?}",
                        profile.current_utilization_percent,
                        profile.supported_runtimes
                    );
                    // If utilization is high and compute units are low, prefer
                    // lighter runtimes (log decision for observability).
                    if compute_pressure > 0.8 && compute_units < 4.0 {
                        tracing::warn!(
                            target: "runtime_selection",
                            "High utilization ({:.0}%) with low compute units ({compute_units:.1}) - \
                             prefer lightweight inference runtime",
                            profile.current_utilization_percent
                        );
                    }
                }

                // Generate hardware_adaptation objectives when inadequate.
                if profile.cpu_cores < 4 || profile.memory_available_mb < 2048 {
                    let objective = AgentGoal {
                        id: format!("hardware_adapt_{}", uuid::Uuid::new_v4()),
                        title: "Hardware adaptation required".to_string(),
                        description: format!(
                            "Current hardware ({0} cores, {1}MB RAM) is below minimum requirements. Consider upgrading or optimizing.",
                            profile.cpu_cores, profile.memory_available_mb
                        ),
                        status: GoalStatus::Discovered,
                        priority: 0.9,
                        source: ObjectiveSource::SystemTrigger,
                        expected_value: 0.8,
                        risk: 0.3,
                        learning_value: 0.5,
                        required_capabilities: Vec::new(),
                        dependencies: Vec::new(),
                        deadline: None,
                        execution_history: Vec::new(),
                        completion_state: None,
                        creation_timestamp: Some(chrono::Utc::now()),
                        last_evaluation: None,
                        ..Default::default()
                    };
                    if let Err(e) = self.queue_guard().enqueue(&objective) {
                        tracing::warn!("Failed to enqueue hardware_adaptation objective: {e}");
                    } else {
                        tracing::info!("Hardware_adaptation objective enqueued");
                    }
                    // G6 (HardwareUpgrade): the hardware profile indicates
                    // inadequacy (§11 L433-442) — raise the research objective
                    // alongside the adaptation goal. The topic is stable
                    // (hardware-upgrade-requirements) so the manager's dedupe
                    // prevents churn across cycles.
                    {
                        let mut research = match self.research_manager.lock() {
                            Ok(guard) => guard,
                            Err(poisoned) => poisoned.into_inner(),
                        };
                        let expected_knowledge = format!(
                            "Hardware requirements research: current profile provides {0} CPU cores and {1}MB available memory, below the loop's minimum (4 cores, 2048MB)",
                            profile.cpu_cores, profile.memory_available_mb
                        );
                        research.create_objective(
                            "hardware-upgrade-requirements".to_string(),
                            crate::scheduler::cooboploop::research::ResearchTrigger::HardwareUpgrade,
                            crate::scheduler::cooboploop::research::PersistenceTarget::Both,
                            expected_knowledge,
                        );
                    }
                }
            }
        } else {
            tracing::debug!("Hardware detection returned empty profile");
        }
    }
}
