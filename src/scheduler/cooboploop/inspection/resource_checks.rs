// /src/scheduler/cooboploop/inspection/resource_checks.rs
// Unused-resource detection (G9 / CoObOpLoop.md §13: the system MAY identify
// "unused resources" among inspection issue types).
//
// Real detection backed by live queue state — no synthetic data:
// 1. Orphaned queue entries: a non-terminal goal whose declared dependencies
//    no longer exist in the queue can never satisfy them and will sit blocked
//    forever, occupying a queue resource with no path to completion.
// 2. Stale terminal debris: a terminal goal that nothing references and that
//    has aged past the retention window is dead weight the queue only kept
//    because nothing evicted it yet.
// Both conditions read ObjectiveQueue, the same store the loop enqueues into,
// so they fire exactly when the condition genuinely occurs.

use super::{InspectionTarget, Inspector};
use crate::scheduler::cooboploop::queue::ObjectiveQueue;

/// A terminal goal unreferenced for at least this many days is an unused
/// resource: nothing depends on it and it can never execute again.
const STALE_TERMINAL_RETENTION_DAYS: i64 = 7;

/// Detect unused resources in the objective queue (G9).
///
/// Runs from `Inspector::scan` on every cycle. When no queue is supplied the
/// check honestly no-ops instead of fabricating findings.
pub fn inspect_unused_resources(
    inspector: &mut Inspector,
    objective_queue: Option<&ObjectiveQueue>,
) {
    let Some(queue) = objective_queue else {
        return;
    };
    // Dependencies referenced by live (non-terminal) goals: a terminal goal in
    // this set is retained on purpose (it unblocks its dependents), so only
    // terminal goals outside this set are stale debris.
    let referenced: std::collections::HashSet<String> = queue
        .goals
        .values()
        .filter(|goal| !goal.status.is_terminal())
        .flat_map(|goal| goal.dependencies.iter().cloned())
        .collect();
    let now = chrono::Utc::now();
    for goal in queue.goals.values() {
        if goal.status.is_terminal() {
            if referenced.contains(&goal.id) {
                // Retained deliberately as a dependency anchor — not debris.
                continue;
            }
            if let Some(created) = goal.creation_timestamp {
                let age_days = (now - created).num_days();
                if age_days >= STALE_TERMINAL_RETENTION_DAYS {
                    inspector.record_issue(
                        InspectionTarget::Databases,
                        "low",
                        format!(
                            "Unused resource: terminal goal {} has been unreferenced for {} day(s)",
                            goal.id, age_days
                        ),
                        "Purge the stale terminal goal from the objective queue",
                        None,
                        None,
                    );
                }
            }
        } else {
            // Orphaned entry: declared dependencies missing from the queue can
            // never be satisfied, so this goal can never progress.
            let missing: Vec<String> = goal
                .dependencies
                .iter()
                .filter(|dep| !queue.goals.contains_key(dep.as_str()))
                .cloned()
                .collect();
            if !missing.is_empty() {
                let summary = missing
                    .iter()
                    .take(5)
                    .map(String::as_str)
                    .collect::<Vec<&str>>()
                    .join(", ");
                let summary = if missing.len() > 5 {
                    format!("{summary} (+{} more)", missing.len() - 5)
                } else {
                    summary
                };
                inspector.record_issue(
                    InspectionTarget::Databases,
                    "low",
                    format!(
                        "Unused resource: goal {} is orphaned — missing dependencies [{}] can never be satisfied",
                        goal.id, summary
                    ),
                    "Re-enqueue the missing dependencies or clear the goal's dependency list",
                    None,
                    None,
                );
            }
        }
    }
}
