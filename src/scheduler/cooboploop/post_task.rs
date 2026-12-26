// /src/CoObOpLoop/post_task.rs
// Post-task evaluation per §8.

use super::queue::AgentGoal;
use super::queue::GoalStatus;
use super::sources::ObjectiveSource;

/// Post-task evaluation struct — answers the 10 questions from §8.
#[derive(Clone)]
pub struct PostTaskEvaluation {
    /// ID of the goal this evaluation describes (§8 durability / §13
    /// "recurring failures"): populated from the selected goal so the
    /// recurring-failure readers (check_repeated_human_intervention,
    /// check_failed_experiments, check_execution_reliability,
    /// check_recovery_procedures) can key persisted rows by goal.
    pub evaluated_goal_id: Option<String>,

    /// Did the task succeed?
    pub did_succeed: bool,

    /// Was the outcome verified?
    pub verification_confirmed: bool,

    /// Unexpected problems encountered.
    pub unexpected_problems: Vec<String>,

    /// Knowledge gaps discovered.
    pub knowledge_gaps: Vec<String>,

    /// New bugs discovered.
    pub new_bugs: Vec<String>,

    /// Capability limitation encountered.
    pub capability_limitation: Option<String>,

    /// Work created by this task.
    pub created_work: Vec<String>,

    /// Efficiency score (0.0–1.0).
    pub efficiency_score: f32,

    /// Adjustment for future planning.
    pub future_planning_adjustment: Option<String>,

    /// Improvement opportunity identified.
    pub improvement_opportunity: Option<String>,

    /// Risk adjustments from learning feedback (§15: Risk Adjustment).
    /// Maps domain → (direction, confidence_impact).
    pub risk_adjustments: Vec<RiskAdjustmentEntry>,
}

/// Risk adjustment entry from learning feedback (§15).
#[derive(Clone)]
pub struct RiskAdjustmentEntry {
    pub domain: String,
    pub direction: String, // "increase" or "decrease"
    pub confidence_impact: f32,
}

impl PostTaskEvaluation {
    /// Create a new post-task evaluation.
    pub fn new() -> Self {
        Self {
            evaluated_goal_id: None,
            did_succeed: false,
            verification_confirmed: false,
            unexpected_problems: Vec::new(),
            knowledge_gaps: Vec::new(),
            new_bugs: Vec::new(),
            capability_limitation: None,
            created_work: Vec::new(),
            efficiency_score: 0.0,
            future_planning_adjustment: None,
            improvement_opportunity: None,
            risk_adjustments: Vec::new(),
        }
    }

    /// Reset all fields to initial state (Fix 5: prevents vector accumulation
    /// across cycles that would generate duplicate goals with fresh UUIDs).
    pub fn reset(&mut self) {
        self.evaluated_goal_id = None;
        self.did_succeed = false;
        self.verification_confirmed = false;
        self.unexpected_problems.clear();
        self.knowledge_gaps.clear();
        self.new_bugs.clear();
        self.capability_limitation = None;
        self.created_work.clear();
        self.efficiency_score = 0.0;
        self.future_planning_adjustment = None;
        self.improvement_opportunity = None;
        self.risk_adjustments.clear();
    }

    /// Generate new AgentGoal entries from evaluation findings.
    pub fn generate_objectives(&self) -> Vec<AgentGoal> {
        let mut goals = Vec::new();
        for problem in &self.unexpected_problems {
            goals.push(self.goal_from_description(problem, "unexpected_problem"));
        }
        for gap in &self.knowledge_gaps {
            goals.push(self.goal_from_description(gap, "knowledge_gap"));
        }
        for bug in &self.new_bugs {
            goals.push(self.goal_from_description(bug, "new_bug"));
        }
        if let Some(ref cap) = self.capability_limitation {
            goals.push(self.goal_from_description(cap, "capability_limitation"));
        }
        if let Some(ref imp) = self.improvement_opportunity {
            goals.push(self.goal_from_description(imp, "improvement_opportunity"));
        }
        // Wire created_work: each work item becomes a goal with elevated priority
        for work in &self.created_work {
            let mut goal = self.goal_from_description(work, "created_work");
            goal.priority = (goal.priority + 0.2).min(1.0);
            goals.push(goal);
        }
        // Wire future_planning_adjustment: include as a goal if set
        if let Some(ref adjustment) = self.future_planning_adjustment {
            let mut goal = self.goal_from_description(adjustment, "future_planning");
            goal.learning_value = 0.8; // planning adjustments have high learning value
            goals.push(goal);
        }
        goals
    }

    fn goal_from_description(&self, desc: &str, source_tag: &str) -> AgentGoal {
        // Stable ID: hash of source_tag + description ensures INSERT OR REPLACE
        // deduplicates instead of creating fresh-UUID spam every cycle.
        let stable_hash = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            source_tag.hash(&mut hasher);
            desc.hash(&mut hasher);
            format!("{:016x}", hasher.finish())
        };
        AgentGoal {
            id: format!("post_task_{}", stable_hash),
            title: format!("Post-task: {}", desc.chars().take(60).collect::<String>()),
            description: desc.to_string(),
            status: GoalStatus::Discovered,
            priority: 0.5,
            source: ObjectiveSource::SystemTrigger,
            expected_value: 0.5,
            risk: 0.5,
            learning_value: 0.5,
            required_capabilities: Vec::new(),
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            ..Default::default()
        }
    }
}

impl Default for PostTaskEvaluation {
    fn default() -> Self {
        Self::new()
    }
}

impl PostTaskEvaluation {
    /// Record which goal this evaluation describes (G5 / §8 durability).
    pub fn set_evaluated_goal_id(&mut self, goal_id: Option<String>) {
        self.evaluated_goal_id = goal_id;
    }

    pub fn set_did_succeed(&mut self, v: bool) {
        self.did_succeed = v;
    }
    pub fn set_verification_confirmed(&mut self, v: bool) {
        self.verification_confirmed = v;
    }
    pub fn add_unexpected_problem(&mut self, s: String) {
        self.unexpected_problems.push(s);
    }
    pub fn add_knowledge_gap(&mut self, s: String) {
        self.knowledge_gaps.push(s);
    }
    pub fn add_new_bug(&mut self, s: String) {
        self.new_bugs.push(s);
    }
    pub fn set_capability_limitation(&mut self, s: String) {
        self.capability_limitation = Some(s);
    }
    pub fn add_created_work(&mut self, s: String) {
        self.created_work.push(s);
    }
    pub fn set_efficiency_score(&mut self, v: f32) {
        self.efficiency_score = v;
    }
    pub fn set_future_planning_adjustment(&mut self, s: String) {
        self.future_planning_adjustment = Some(s);
    }
    pub fn set_improvement_opportunity(&mut self, s: String) {
        self.improvement_opportunity = Some(s);
    }
    /// Wire `created_work` and `future_planning_adjustment` fields by returning a summary.
    pub fn summarize(&self) -> String {
        let work_count = self.created_work.len();
        let planning = self
            .future_planning_adjustment
            .clone()
            .unwrap_or_else(|| "none".to_string());
        format!("work={work_count} planning={planning}")
    }

    /// Apply a risk adjustment from learning feedback (§15: Risk Adjustment).
    /// When confidence increases, boost probability_of_success for future evaluations.
    pub fn increase_trust(&mut self, domain: &str, confidence_impact: f32) {
        self.risk_adjustments.push(RiskAdjustmentEntry {
            domain: domain.to_string(),
            direction: "increase".to_string(),
            confidence_impact,
        });
        tracing::debug!(
            "Risk adjustment: increased trust in '{}' by {:.2}",
            domain,
            confidence_impact
        );
    }

    /// Apply a risk adjustment from learning feedback (§15: Risk Adjustment).
    /// When confidence decreases, reduce probability_of_success for future evaluations.
    pub fn decrease_trust(&mut self, domain: &str, confidence_impact: f32) {
        self.risk_adjustments.push(RiskAdjustmentEntry {
            domain: domain.to_string(),
            direction: "decrease".to_string(),
            confidence_impact,
        });
        tracing::debug!(
            "Risk adjustment: decreased trust in '{}' by {:.2}",
            domain,
            confidence_impact
        );
    }

    /// Get risk adjustments for a specific domain.
    pub fn get_risk_adjustments(&self, domain: &str) -> Vec<&RiskAdjustmentEntry> {
        self.risk_adjustments
            .iter()
            .filter(|r| r.domain == domain)
            .collect()
    }

    /// Net priority modifier for a goal from learned risk adjustments
    /// (§15 Learning Feedback: "Learning SHALL allow future Objective
    /// Evaluation and Planning to improve"). Domains are experience titles;
    /// a goal belongs to a domain when the domain appears in its title or
    /// description (case-insensitive containment). Each matching entry
    /// shifts the modifier by +/- confidence_impact * 0.1, so trust learned
    /// from past experience observably adjusts future goal selection.
    pub fn goal_priority_modifier(&self, goal: &AgentGoal) -> f32 {
        let mut domains: Vec<&str> = self
            .risk_adjustments
            .iter()
            .map(|entry| entry.domain.as_str())
            .collect();
        domains.sort_unstable();
        domains.dedup();
        let title = goal.title.to_lowercase();
        let description = goal.description.to_lowercase();
        let mut modifier = 0.0f32;
        for domain in domains {
            let domain_lower = domain.to_lowercase();
            if title.contains(&domain_lower) || description.contains(&domain_lower) {
                for entry in self.get_risk_adjustments(domain) {
                    let sign = if entry.direction == "increase" {
                        1.0
                    } else {
                        -1.0
                    };
                    modifier += sign * entry.confidence_impact * 0.1;
                }
            }
        }
        modifier
    }
}
