//! Human approval queue (Architecture Chapter 12, "Human Approval"):
//! certain actions require explicit approval — deleting files, modifying
//! repositories, sending email, purchasing items, executing shell commands,
//! accessing sensitive data, changing system configuration. "The Execution
//! Engine pauses and waits for authorization before continuing."
//!
//! The doc defines no MCP tool for approvals, so this is an internal
//! producer/consumer pair sharing ONE queue instance (Clone shares the same
//! `Arc<Mutex<Vec<...>>>`, producer and consumer observe one queue):
//! - Producer: `WorkflowEngine::execute_step` gates sensitive step actions
//!   through [`ApprovalQueue::submit`]; the step pauses (fails with a clear
//!   "awaiting human approval" error) until the request is resolved.
//! - Consumer: the human action path (`HumanAction::ApproveAction` /
//!   `HumanAction::RejectProposal` dispatched from the cooboploop human
//!   MCP tools) resolves real requests via [`ApprovalQueue::approve`] /
//!   [`ApprovalQueue::reject`]. Once approved, subsequent runs of the gated
//!   action proceed without re-approval.

use std::sync::{Arc, Mutex};

/// A single human-approval request.
#[derive(Debug, Clone)]
pub struct ApprovalRequest {
    /// Unique request identifier (returned by `submit`, used to resolve).
    pub id: String,
    /// The gated action name (e.g. "delete_file", "run_command").
    pub action: String,
    /// Why the approval is needed (step name / context).
    pub reason: String,
    /// Creation timestamp (epoch seconds).
    pub created_at: i64,
    /// Human decision: None = pending, Some(true) = approved,
    /// Some(false) = rejected.
    pub decided: Option<bool>,
    /// Decision timestamp (epoch seconds), if decided.
    pub decided_at: Option<i64>,
}

/// Shared human-approval queue. Cloning shares the same inner state, so the
/// producer side (workflow engine gate) and the consumer side (human action
/// dispatch) operate on ONE queue.
#[derive(Debug, Clone)]
pub struct ApprovalQueue {
    requests: Arc<Mutex<Vec<ApprovalRequest>>>,
}

impl ApprovalQueue {
    /// Create an empty approval queue.
    ///
    /// Live caller: `App::new` in
    /// `src/api/bridge/app/initialization/mod.rs` (single app-wide instance,
    /// shared into McpContext, the workflow engine, and the human handler).
    pub fn new() -> Self {
        Self {
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Submit an approval request for a sensitive action; returns the request
    /// id the human path must resolve.
    ///
    /// Live caller: `WorkflowEngine::execute_step` approval gate in
    /// `src/execution/workflows/engine/core.rs`.
    pub fn submit(&self, action: &str, reason: &str) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let request = ApprovalRequest {
            id: id.clone(),
            action: action.to_string(),
            reason: reason.to_string(),
            created_at: chrono::Utc::now().timestamp(),
            decided: None,
            decided_at: None,
        };
        match self.requests.lock() {
            Ok(mut requests) => requests.push(request),
            Err(poisoned) => poisoned.into_inner().push(request),
        }
        id
    }

    /// True when a previously approved decision covers this action (the gate
    /// in `execute_step` lets the action proceed).
    ///
    /// Live caller: `WorkflowEngine::execute_step` approval gate.
    pub fn has_approved_decision(&self, action: &str) -> bool {
        self.with_requests(|requests| {
            requests
                .iter()
                .any(|request| request.action == action && request.decided == Some(true))
        })
    }

    /// Resolve a pending request as approved; true when a request matched.
    ///
    /// Live caller: `HumanActionHandler::dispatch` (ApproveAction arm) in
    /// `src/scheduler/cooboploop/human.rs`.
    pub fn approve(&self, request_id: &str) -> bool {
        self.resolve(request_id, true)
    }

    /// Resolve a pending request as rejected; true when a request matched.
    ///
    /// Live caller: `HumanActionHandler::dispatch` (RejectProposal arm).
    pub fn reject(&self, request_id: &str) -> bool {
        self.resolve(request_id, false)
    }

    /// Record a decision on the request with the given id; returns whether a
    /// request matched.
    fn resolve(&self, request_id: &str, approved: bool) -> bool {
        self.with_requests(|requests| {
            if let Some(request) = requests.iter_mut().find(|request| request.id == request_id) {
                request.decided = Some(approved);
                request.decided_at = Some(chrono::Utc::now().timestamp());
                true
            } else {
                false
            }
        })
    }

    /// Lock the request list, recovering from poisoning (the queue is shared
    /// across threads; a poisoned lock still holds valid decisions).
    fn with_requests<T>(&self, f: impl FnOnce(&mut Vec<ApprovalRequest>) -> T) -> T {
        match self.requests.lock() {
            Ok(mut requests) => f(&mut requests),
            Err(poisoned) => f(&mut poisoned.into_inner()),
        }
    }
}

impl Default for ApprovalQueue {
    fn default() -> Self {
        Self::new()
    }
}

/// Action-name categories that require explicit human approval before the
/// execution engine proceeds (spec Chapter 12 "Human Approval" example list:
/// deleting files, modifying repositories, sending email, purchasing items,
/// executing shell commands, accessing sensitive data, changing system
/// configuration).
///
/// Live caller: `WorkflowEngine::execute_step` approval gate.
pub fn requires_approval(action: &str) -> bool {
    const SENSITIVE_FRAGMENTS: &[&str] = &[
        "delete",
        "remove",
        "modify_repo",
        "run_command",
        "execute_command",
        "shell",
        "bash",
        "cmd",
        "email",
        "purchase",
        "buy",
        "config",
        "sensitive",
    ];
    let lowered = action.to_lowercase();
    SENSITIVE_FRAGMENTS
        .iter()
        .any(|fragment| lowered.contains(fragment))
}
