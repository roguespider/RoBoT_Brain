use serde_json;
use std::sync::{Arc, Mutex};

use crate::api::bridge::tools::ToolOutput;
use crate::api::bridge::tools::cooboploop::inputs::*;
use crate::scheduler::cooboploop::queue::{AgentGoal, GoalStatus, ObjectiveQueue};
use crate::scheduler::cooboploop::sources::ObjectiveSource;

/// Execute cooboploop_get_hardware_profile (T8.10)
pub async fn execute_cooboploop_get_hardware_profile(
    hardware_discovery: &Arc<Mutex<crate::scheduler::cooboploop::hardware::HardwareDiscovery>>,
    hardware_registry: &Arc<Mutex<crate::scheduler::cooboploop::hardware::HardwareRegistry>>,
) -> ToolOutput {
    let mut registry = match hardware_registry.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let stored_profile = registry.latest();
    let mut discovery = match hardware_discovery.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let profile = if let Some(profile) = stored_profile {
        discovery.set_profile(profile.clone());
        discovery.update_snapshots();
        profile
    } else if let Some(profile) = discovery.detect() {
        if let Err(error) = registry.update(&profile) {
            tracing::warn!("Failed to update hardware registry: {}", error);
        }
        // Keep the discovery's current profile honest: the just-detected
        // profile IS the current one (matches the stored-profile branch).
        discovery.set_profile(profile.clone());
        discovery.update_snapshots();
        profile
    } else {
        crate::scheduler::cooboploop::hardware::HardwareProfile::default()
    };
    // G7 (§12 stages 4-5): surface the runtime-tier selection decision. The
    // registry value is what the cognitive cycle recorded; when no cycle has
    // run yet, derive it from the profile so the tool always reports the
    // bounded mapping instead of nothing.
    let selected_runtime_tier = registry
        .runtime_tier()
        .map(str::to_string)
        .unwrap_or_else(|| {
            crate::scheduler::cooboploop::hardware::derive_runtime_tier(&profile).to_string()
        });
    ToolOutput::success(serde_json::json!({
        "message": "Hardware profile retrieved",
        "status": "ok",
        "profile": profile,
        "selected_runtime_tier": selected_runtime_tier,
        // Wired getters: discovery state is observable through this tool.
        "current_profile": discovery.current_profile(),
        "latest_snapshot": discovery.latest_snapshot(),
    }))
}

/// Execute cooboploop_detect_hardware_changes (T8.11)
pub async fn execute_cooboploop_detect_hardware_changes(
    hardware_discovery: &Arc<Mutex<crate::scheduler::cooboploop::hardware::HardwareDiscovery>>,
    hardware_registry: &Arc<Mutex<crate::scheduler::cooboploop::hardware::HardwareRegistry>>,
    objective_queue: &Arc<Mutex<ObjectiveQueue>>,
) -> ToolOutput {
    // Scoped block: the registry/discovery guards drop at the end of this
    // block, so they are not held while the objective queue is locked below.
    let (changes, current) = {
        let mut registry = match hardware_registry.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let previous = registry.latest();
        let mut discovery = match hardware_discovery.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(previous_profile) = previous {
            discovery.set_profile(previous_profile);
            discovery.update_snapshots();
        }
        let current = discovery.detect().unwrap_or_default();
        // Call detect_hardware_changes ONCE before updating the registry (Fix 10).
        // Calling it twice diffs the just-updated profile against itself, losing real changes.
        let changes = discovery.detect_hardware_changes();
        tracing::debug!(changes = ?changes, "Hardware changes detected");
        if let Err(error) = registry.update(&current) {
            tracing::warn!("Failed to update hardware registry: {}", error);
        }
        (changes, current)
    };
    // Close the detect->adapt loop (CoObOpLoop.md §12): feed non-empty diffs
    // into the shared objective queue as a hardware-adaptation goal.
    let mut adaptation_goal_enqueued = false;
    let mut adaptation_goal_id: Option<String> = None;
    if !changes.is_empty() {
        // Stable ID: hash of the change count and each change string ensures
        // repeated identical drift dedupes via INSERT OR REPLACE instead of
        // creating fresh-UUID spam on every detection.
        let stable_hash = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            changes.len().hash(&mut hasher);
            for change in &changes {
                change.hash(&mut hasher);
            }
            format!("{:016x}", hasher.finish())
        };
        let goal_id = format!("hardware_adapt_{}", stable_hash);
        let change_count = changes.len();
        let summary = changes
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<String>>()
            .join("; ");
        let description = if change_count > 5 {
            format!("{} (+{} more)", summary, change_count - 5)
        } else {
            summary
        };
        let description = description.chars().take(500).collect::<String>();
        let objective = AgentGoal {
            id: goal_id.clone(),
            title: "Hardware change detected - adaptation required".to_string(),
            description,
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
        let mut queue = match objective_queue.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        match queue.enqueue(&objective) {
            Ok(()) => {
                adaptation_goal_enqueued = true;
                adaptation_goal_id = Some(goal_id);
                tracing::info!("Hardware adaptation objective enqueued");
            }
            Err(error) => {
                tracing::warn!("Failed to enqueue hardware adaptation objective: {}", error);
            }
        }
    }
    ToolOutput::success(serde_json::json!({
        "message": "Hardware changes detected",
        "status": "ok",
        "changes": changes,
        "change_count": changes.len(),
        "current_profile": current,
        "adaptation_goal_enqueued": adaptation_goal_enqueued,
        "adaptation_goal_id": adaptation_goal_id,
    }))
}

/// Execute cooboploop_run_inspection (T8.17)
pub async fn execute_cooboploop_run_inspection(
    input: CooboploopRunInspectionInput,
    objective_queue: &Arc<Mutex<ObjectiveQueue>>,
) -> ToolOutput {
    use crate::scheduler::cooboploop::inspection::{InspectionTarget, Inspector};

    let target_filter = match input.target.as_deref() {
        Some(value) => match value.parse::<InspectionTarget>() {
            Ok(target) => Some(target),
            Err(error) => return ToolOutput::error(error),
        },
        None => None,
    };
    let mut inspector = Inspector::new();
    // G9: pass the live queue so unused-resource detection runs on every
    // inspection. The guard is scoped so it is released before the enqueue
    // loop below re-locks the queue.
    let scanned = {
        let queue = match objective_queue.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        inspector.scan(Some(&queue))
    };
    let issues: Vec<_> = scanned
        .into_iter()
        .filter(|issue| {
            target_filter
                .as_ref()
                .is_none_or(|target| issue.target == *target)
        })
        .collect();
    let objectives = Inspector::issues_to_objectives(&issues);
    let objective_ids: Vec<String> = objectives
        .iter()
        .map(|objective| objective.id.clone())
        .collect();
    let mut queue = match objective_queue.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    for objective in &objectives {
        if let Err(error) = queue.enqueue(objective) {
            return ToolOutput::error(format!(
                "Failed to enqueue inspection objective {}: {error}",
                objective.id
            ));
        }
    }
    ToolOutput::success(serde_json::json!({
        "message": "Inspection completed",
        "status": "ok",
        "target_filter": target_filter.map(|target| target.to_string()),
        "issues_found": issues.len(),
        "objectives_generated": objectives.len(),
        "issues": issues,
        "objective_ids": objective_ids,
    }))
}
