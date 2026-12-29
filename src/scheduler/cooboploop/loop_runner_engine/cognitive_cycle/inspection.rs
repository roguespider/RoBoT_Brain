//! Inspection scanning — software inspection wiring for the cycle.
//!
//! Split out of the original `cognitive_cycle.rs` (LARGE_FILE_REFACTOR.md):
//! scans the live queue for issues, persists detected issues, and enqueues
//! inspection objectives.

use crate::scheduler::cooboploop::inspection::Inspector;
use crate::scheduler::cooboploop::loop_runner_engine::LoopRunner;

impl LoopRunner {
    /// Wire software inspection into the cycle (Section 13).
    pub(crate) fn wire_inspection(&mut self) {
        if let Ok(mut inspector) = self.inspector.lock() {
            // G9: pass the live queue so unused-resource detection runs every
            // cycle. The guard is scoped so it is released before the enqueue
            // loop below re-locks the queue.
            let issues = {
                let queue = self.queue_guard();
                inspector.scan(Some(&queue))
            };
            if !issues.is_empty() {
                tracing::debug!("Inspection found {} issues", issues.len());
                // Persist detected issues so the system-trigger readers
                // (check_unresolved_errors, check_hardware_problems,
                // check_error_detection) and the human-input maintenance
                // request source observe real rows.
                if let Err(e) = self.persist_inspection_issues(&issues) {
                    tracing::warn!("Failed to persist inspection issues: {e}");
                }
                let objectives = Inspector::issues_to_objectives(&issues);
                for obj in &objectives {
                    if let Err(e) = self.queue_guard().enqueue(obj) {
                        tracing::warn!("Failed to enqueue inspection objective: {e}");
                    }
                }
                tracing::debug!("Enqueued {} inspection objectives", objectives.len());
            } else {
                tracing::debug!("Inspection passed: no issues detected");
            }
        }
    }

    /// Persist detected inspection issues to the inspection_issues table
    /// (CoObOpLoop.md §3.3 / §3.1). The system-trigger readers
    /// (check_unresolved_errors, check_hardware_problems, check_error_detection)
    /// and the human-input maintenance-request source query this table; the
    /// unique index on (target, severity, description) plus INSERT OR IGNORE
    /// deduplicates issues that recur across cycles.
    fn persist_inspection_issues(
        &self,
        issues: &[crate::scheduler::cooboploop::inspection::InspectionIssue],
    ) -> Result<(), String> {
        let db_path = crate::scheduler::cooboploop::sources::helpers::resolve_db_path();
        let conn = rusqlite::Connection::open(&db_path)
            .map_err(|e| format!("Failed to open database for inspection issues: {e}"))?;
        for issue in issues {
            conn.execute(
                "INSERT OR IGNORE INTO inspection_issues (
                    target, severity, description, recommended_action
                ) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![
                    issue.target.to_string(),
                    issue.severity,
                    issue.description,
                    issue.recommended_action,
                ],
            )
            .map_err(|e| format!("Failed to insert inspection issue row: {e}"))?;
        }
        Ok(())
    }
}
