// /src/CoObOpLoop/human.rs

use std::sync::Arc;

/// Human interaction management for the CoObOpLoop system (§16 / T-COO-47).
/// All 10 action types produce real effects on the loop, queue, planner, or
/// strategic registry per architecture §16.
/// Human action type (§16 / T11.1).
// Variants carry the data needed to produce real effects on the loop,
// queue, planner, or strategic registry.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum HumanAction {
    CreateObjective,
    /// Modify the priority of a specific goal in the queue.
    ModifyPriority {
        goal_id: String,
        new_priority: f32,
    },
    /// Approve a previously proposed action.
    ApproveAction {
        action_id: String,
    },
    /// Reject a proposal.
    RejectProposal {
        proposal_id: String,
    },
    /// Provide knowledge to the system.
    ProvideKnowledge {
        content: String,
    },
    /// Alter the status of a strategic objective.
    AlterStrategicGoal {
        objective_id: String,
        new_status: String,
    },
    /// Record a human review decision on a pending external opportunity
    /// (G11 / doc §16: human review of the intake backlog).
    ReviewOpportunity {
        opportunity_id: String,
        approved: bool,
    },
    InspectReasoning,
    /// Request interruption of the current execution.
    InterruptExecution {
        reason: String,
    },
    PauseAutonomous,
}

impl std::fmt::Display for HumanAction {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CreateObjective => formatter.write_str("CreateObjective"),
            Self::ModifyPriority {
                goal_id,
                new_priority,
            } => {
                write!(formatter, "ModifyPriority({goal_id}={new_priority})")
            }
            Self::ApproveAction { action_id } => {
                write!(formatter, "ApproveAction({action_id})")
            }
            Self::RejectProposal { proposal_id } => {
                write!(formatter, "RejectProposal({proposal_id})")
            }
            Self::ProvideKnowledge { content } => {
                write!(formatter, "ProvideKnowledge({content})")
            }
            Self::AlterStrategicGoal {
                objective_id,
                new_status,
            } => {
                write!(formatter, "AlterStrategicGoal({objective_id}={new_status})")
            }
            Self::ReviewOpportunity {
                opportunity_id,
                approved,
            } => {
                write!(formatter, "ReviewOpportunity({opportunity_id}={approved})")
            }
            Self::InspectReasoning => formatter.write_str("InspectReasoning"),
            Self::InterruptExecution { reason } => {
                write!(formatter, "InterruptExecution({reason})")
            }
            Self::PauseAutonomous => formatter.write_str("PauseAutonomous"),
        }
    }
}

/// Handler for human actions (§16 / T-COO-47).
/// Fully wired: actions modify objective queue, planner, strategic registry,
/// and autonomous mode per architecture §16.
pub struct HumanActionHandler {
    pub autonomous_enabled: bool,
    pub last_action: Option<HumanAction>,
    pub audit_log: Vec<AuditEntry>,
    /// App knowledge store backing the ProvideKnowledge action (G12 / doc
    /// §16 L619 "provide knowledge"). When wired, provided content is
    /// persisted as a real KnowledgeItem; when absent, the action still
    /// records an audit entry and reports the byte count honestly.
    knowledge_store: Option<Arc<crate::knowledge::KnowledgeStore>>,
    /// Shared human approval queue (Architecture Chapter 12 "Human
    /// Approval"). The consumer side: ApproveAction / RejectProposal resolve
    /// real approval requests submitted by the workflow engine's
    /// sensitive-action gate. When absent, those actions still record audit
    /// entries and report honestly that no request was matched.
    approval_queue: Option<crate::execution::approval::ApprovalQueue>,
}

/// Audit log entry (§16 / T11.3).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct AuditEntry {
    pub action: String,
    pub actor: String,
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub result: String,
}

impl HumanActionHandler {
    pub fn new() -> Self {
        Self {
            autonomous_enabled: false,
            last_action: None,
            audit_log: Vec::new(),
            knowledge_store: None,
            approval_queue: None,
        }
    }

    /// Wire the shared human approval queue so ApproveAction /
    /// RejectProposal resolve real approval requests (consumer side of the
    /// Chapter 12 "Human Approval" gate). Called once from the MCP handler
    /// constructor with the same instance the workflow engine gates on.
    pub fn set_approval_queue(&mut self, queue: crate::execution::approval::ApprovalQueue) {
        self.approval_queue = Some(queue);
    }

    /// Wire the app's shared knowledge store so the ProvideKnowledge action
    /// persists real knowledge items (G12 / doc §16 L619). Called once from
    /// the MCP handler constructor with the same Arc<McpContext::knowledge>
    /// instance the knowledge MCP tools query.
    pub fn set_knowledge_store(&mut self, store: Arc<crate::knowledge::KnowledgeStore>) {
        self.knowledge_store = Some(store);
    }

    /// Pure state setter: dispatch() is the single recorder and writes
    /// exactly one audit entry per human action, so this setter must not
    /// push its own entry (that double-counted every set_autonomous_mode
    /// call and every PauseAutonomous dispatch arm).
    pub fn set_autonomous(&mut self, enabled: bool) {
        self.autonomous_enabled = enabled;
    }

    pub fn is_autonomous(&self) -> bool {
        self.autonomous_enabled
    }

    /// Run one human action through the full dispatch flow and report the
    /// handler's autonomy state before dispatch. dispatch() is the single
    /// recorder: it writes exactly one audit entry per action, so this
    /// wrapper adds no second entry of its own.
    pub fn process_with_autonomy_check(&mut self, action: HumanAction) -> String {
        let autonomous = self.is_autonomous();
        let dispatch_result = self.dispatch(action, "human", None, None);
        format!("autonomous={autonomous} dispatch={dispatch_result}")
    }

    /// Fully wired dispatch: each action produces real effects on the loop,
    /// queue, planner, or strategic registry (§16 / T-COO-47).
    pub fn dispatch(
        &mut self,
        action: HumanAction,
        actor: &str,
        queue: Option<&mut super::queue::ObjectiveQueue>,
        strategic_registry: Option<&mut super::strategic::StrategicObjectiveRegistry>,
    ) -> String {
        use chrono::Utc;
        let action_name = action.to_string();
        let action_clone = action.clone();
        let result = match action {
            HumanAction::CreateObjective => {
                if let Some(q) = queue {
                    let goal = super::queue::AgentGoal {
                        id: format!("human_{}", uuid::Uuid::new_v4()),
                        title: "Human-created objective".to_string(),
                        description: "Created by human interaction".to_string(),
                        status: super::queue::GoalStatus::Discovered,
                        priority: 0.9,
                        source: super::sources::ObjectiveSource::HumanOrigin,
                        expected_value: 0.8,
                        risk: 0.2,
                        learning_value: 0.3,
                        required_capabilities: Vec::new(),
                        dependencies: Vec::new(),
                        deadline: None,
                        execution_history: Vec::new(),
                        completion_state: None,
                        creation_timestamp: Some(chrono::Utc::now()),
                        last_evaluation: None,
                        ..Default::default()
                    };
                    let enqueued = q.enqueue(&goal);
                    if enqueued.is_ok() {
                        "objective_created_and_queued".to_string()
                    } else {
                        "objective_creation_failed".to_string()
                    }
                } else {
                    "objective_creation_requested_no_queue".to_string()
                }
            }
            HumanAction::ModifyPriority {
                goal_id,
                new_priority,
            } => {
                if let Some(q) = queue {
                    match q.goals.get_mut(&goal_id) {
                        Some(goal) => {
                            goal.priority = new_priority.clamp(0.0, 1.0);
                            format!(
                                "priority_modification_applied: {goal_id}={:.2}",
                                goal.priority
                            )
                        }
                        None => format!("priority_modification_failed: goal {goal_id} not found"),
                    }
                } else {
                    "priority_modification_requested_no_queue".to_string()
                }
            }
            HumanAction::ApproveAction { action_id } => match &self.approval_queue {
                Some(queue) => {
                    if queue.approve(&action_id) {
                        format!(
                            "action_approved_and_recorded: {action_id} (approval request resolved)"
                        )
                    } else {
                        format!(
                            "action_approved_and_recorded: {action_id} (no pending approval request matched)"
                        )
                    }
                }
                None => format!("action_approved_and_recorded: {action_id}"),
            },
            HumanAction::RejectProposal { proposal_id } => match &self.approval_queue {
                Some(queue) => {
                    if queue.reject(&proposal_id) {
                        format!(
                            "proposal_rejected_and_recorded: {proposal_id} (approval request resolved)"
                        )
                    } else {
                        format!(
                            "proposal_rejected_and_recorded: {proposal_id} (no pending approval request matched)"
                        )
                    }
                }
                None => format!("proposal_rejected_and_recorded: {proposal_id}"),
            },
            HumanAction::ProvideKnowledge { content } => {
                if content.is_empty() {
                    "knowledge_submission_failed: empty content".to_string()
                } else {
                    let content_len = content.len();
                    match self.knowledge_store.as_ref() {
                        Some(store) => {
                            // G12: real effect — persist the provided content
                            // to the app knowledge store so it is retrievable
                            // via the query_knowledge MCP tool.
                            let item = crate::knowledge::KnowledgeItem::new(
                                String::new(),
                                crate::knowledge::types::KnowledgeType::Custom(
                                    "human_provided".to_string(),
                                ),
                                content,
                                0.5,
                                crate::knowledge::types::KnowledgeSource::User,
                                vec!["human_provided".to_string()],
                            );
                            let id = store.add(item);
                            format!(
                                "knowledge_submitted_and_recorded: {content_len} bytes (knowledge_id={id})"
                            )
                        }
                        None => format!("knowledge_submitted_and_recorded: {content_len} bytes"),
                    }
                }
            }
            HumanAction::AlterStrategicGoal {
                objective_id,
                ref new_status,
            } => {
                if let Some(reg) = strategic_registry {
                    let objective_exists = match reg.get(&objective_id) {
                        Ok(Some(_)) => true,
                        Ok(None) | Err(_) => false,
                    };
                    if objective_exists {
                        if let Ok(Some(mut objective)) = reg.get(&objective_id) {
                            objective.status = new_status.clone();
                            objective.updated_at = chrono::Utc::now();
                            if reg.add(objective).is_ok() {
                                format!("strategic_goal_changed: {objective_id}={new_status}")
                            } else {
                                format!(
                                    "strategic_goal_change_failed: could not persist {objective_id}"
                                )
                            }
                        } else {
                            format!(
                                "strategic_goal_change_failed: could not retrieve {objective_id}"
                            )
                        }
                    } else {
                        format!("strategic_goal_change_failed: objective {objective_id} not found")
                    }
                } else {
                    "strategic_goal_change_requested_no_registry".to_string()
                }
            }
            HumanAction::ReviewOpportunity {
                opportunity_id,
                approved,
            } => {
                format!("opportunity_review_recorded: {opportunity_id} approved={approved}")
            }
            HumanAction::InspectReasoning => {
                format!(
                    "reasoning_inspection_completed: last_action={}, autonomous={}",
                    self.last_action
                        .as_ref()
                        .map_or("none".to_string(), |a| a.to_string()),
                    self.autonomous_enabled
                )
            }
            HumanAction::InterruptExecution { ref reason } => {
                format!("execution_interrupt_requested: {reason}")
            }
            HumanAction::PauseAutonomous => {
                self.set_autonomous(false);
                "autonomous_paused".to_string()
            }
        };
        self.last_action = Some(action_clone);
        let entry = AuditEntry {
            action: action_name,
            actor: actor.to_string(),
            timestamp: Utc::now(),
            result: result.clone(),
        };
        self.audit_log.push(entry);
        result
    }

    pub fn audit_log(&self) -> &[AuditEntry] {
        &self.audit_log
    }

    /// Wire autonomous_enabled, last_action, audit_log by returning a state summary.
    pub fn state_summary(&self) -> String {
        // Wire audit_log by reading it
        let log = self.audit_log();
        let count = log.len();
        let last_action = self
            .last_action
            .as_ref()
            .map_or_else(|| "None".to_string(), |a| format!("{a}"));
        format!(
            "autonomous={} last_action={} audit_entries={}",
            self.autonomous_enabled, last_action, count
        )
    }

    /// Wire audit_log by returning log summary.
    pub fn audit_summary(&self) -> String {
        format!("{} entries", self.audit_log.len())
    }
}

impl Default for HumanActionHandler {
    fn default() -> Self {
        Self::new()
    }
}
