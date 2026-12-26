// /src/CoObOpLoop/opportunity/intake.rs
// Opportunity intake pipeline (§T12.6 — T12.15 / §17 / T-COO-48).
//
// process() executes every §17 pipeline stage in order (parse is performed by
// the source adapters; understand, estimate, capability check, resource check,
// risk check, value check, then the accept/reject/defer decision). Live external
// feeds are wired: ExternalOpportunitySource::discover runs this pipeline and
// collect_objectives enqueues resulting goals every cognitive cycle. The
// never-auto-accept policy parks deferred opportunities as GoalStatus::Deferred
// queue goals which select_objective never dispatches, surfaced for human review
// via the handler's pending_opportunities backlog (durable through
// OpportunityResultStore).

use super::types::{
    IntakeDecision, IntakeResult, Opportunity, ResourceAssessment, RiskAssessment, ValueAssessment,
};
use crate::scheduler::cooboploop::capability;
use crate::scheduler::cooboploop::hardware;
use crate::scheduler::cooboploop::queue::AgentGoal;
use crate::scheduler::cooboploop::queue::GoalStatus;
use crate::scheduler::cooboploop::sources::ObjectiveSource;

pub struct OpportunityIntake {
    pub default_policy_never_auto_accept: bool,
}

impl OpportunityIntake {
    pub fn new() -> Self {
        Self {
            default_policy_never_auto_accept: true, // §T12.15
        }
    }

    fn understand(&self, opportunity: &Opportunity) -> Opportunity {
        let mut understood = opportunity.clone();
        if understood.requirements.is_empty() {
            understood.requirements = understood
                .title
                .split([',', ';', '|'])
                .map(str::trim)
                .filter(|requirement| !requirement.is_empty())
                .map(str::to_string)
                .collect();
        }

        let searchable_text =
            format!("{} {}", understood.title, understood.requirements.join(" ")).to_lowercase();
        for capability_name in ["rust", "mcp", "http", "sqlite", "testing"] {
            let capability = capability::CapabilityId::from_string(capability_name);
            if searchable_text.contains(capability_name)
                && !understood.required_capabilities.contains(&capability)
            {
                understood.required_capabilities.push(capability);
            }
        }

        understood
    }

    fn estimate(&self, opportunity: &mut Opportunity) {
        let requirement_weight = opportunity.requirements.len().max(1) as f32;
        let capability_weight = opportunity.required_capabilities.len() as f32 * 0.5;
        if opportunity.expected_effort <= 0.0 {
            opportunity.expected_effort = requirement_weight + capability_weight;
        }
        if opportunity.expected_value <= 0.0 {
            opportunity.expected_value = requirement_weight + capability_weight;
        }
    }

    fn decide(
        &self,
        opportunity: &Opportunity,
        has_capability_gap: bool,
        resources_sufficient: bool,
        risk: &RiskAssessment,
        value: &ValueAssessment,
    ) -> (IntakeDecision, String) {
        if opportunity
            .deadline
            .is_some_and(|deadline| deadline < chrono::Utc::now())
        {
            return (
                IntakeDecision::Reject,
                "Rejected because the opportunity deadline has passed".to_string(),
            );
        }
        if risk.score >= 0.9 {
            return (
                IntakeDecision::Reject,
                "Rejected because assessed risk is critically high".to_string(),
            );
        }
        if value.value_ratio < 0.1 {
            return (
                IntakeDecision::Reject,
                "Rejected because expected value is negligible relative to effort".to_string(),
            );
        }
        if has_capability_gap || !resources_sufficient || !risk.acceptable || !value.worthwhile {
            return (
                IntakeDecision::Defer,
                "Deferred until capability, resource, risk, or value constraints improve"
                    .to_string(),
            );
        }
        if self.default_policy_never_auto_accept {
            return (
                IntakeDecision::Defer,
                "Deferred for mandatory human review".to_string(),
            );
        }
        (
            IntakeDecision::Accept,
            "Accepted because all checks passed and policy permits automatic acceptance"
                .to_string(),
        )
    }

    fn value_check(&self, opportunity: &Opportunity) -> ValueAssessment {
        let value_ratio = if opportunity.expected_effort > 0.0 {
            opportunity.expected_value / opportunity.expected_effort
        } else {
            0.0
        };
        let worthwhile = value_ratio.is_finite() && value_ratio >= 0.5;
        ValueAssessment {
            expected_value: opportunity.expected_value,
            expected_effort: opportunity.expected_effort,
            value_ratio,
            worthwhile,
        }
    }

    fn risk_check(
        &self,
        opportunity: &Opportunity,
        capabilities: &capability::CapabilityComparison,
        resources: &ResourceAssessment,
    ) -> RiskAssessment {
        let mut score = 0.0_f32;
        let mut factors = Vec::new();
        if !capabilities.unavailable.is_empty() {
            score += 0.4;
            factors.push("One or more required capabilities are unavailable".to_string());
        }
        if !capabilities.insufficient.is_empty() {
            score += 0.3;
            factors.push("One or more required capabilities are insufficient".to_string());
        }
        if !capabilities.uncertain.is_empty() {
            score += 0.1;
            factors.push("One or more required capabilities are uncertain".to_string());
        }
        if !resources.sufficient {
            score += 0.3;
            factors.push(resources.reason.clone());
        }
        if opportunity
            .deadline
            .is_some_and(|deadline| deadline < chrono::Utc::now())
        {
            score += 0.2;
            factors.push("Opportunity deadline has already passed".to_string());
        }
        let bounded_score = score.clamp(0.0, 1.0);
        RiskAssessment {
            score: bounded_score,
            factors,
            acceptable: bounded_score <= 0.6,
        }
    }

    fn resource_check(&self, opportunity: &Opportunity) -> ResourceAssessment {
        let required_memory_mb = (opportunity.expected_effort.ceil() as u64)
            .saturating_mul(64)
            .max(128);
        let required_storage_gb = (f64::from(opportunity.expected_effort) * 0.05).max(0.05);
        let discovery = hardware::HardwareDiscovery::new();
        let Some(profile) = discovery.detect() else {
            return ResourceAssessment {
                required_memory_mb,
                available_memory_mb: 0,
                required_storage_gb,
                available_storage_gb: 0.0,
                sufficient: false,
                reason: "Hardware availability could not be detected".to_string(),
            };
        };
        let telemetry_available =
            profile.memory_available_mb > 0 && profile.storage_available_gb > 0.0;
        let sufficient = telemetry_available
            && profile.memory_available_mb >= required_memory_mb
            && profile.storage_available_gb >= required_storage_gb;
        let reason = if !telemetry_available {
            "Memory or storage availability is unknown".to_string()
        } else if sufficient {
            "Available memory and storage satisfy the estimated effort".to_string()
        } else {
            "Estimated effort exceeds available memory or storage".to_string()
        };
        ResourceAssessment {
            required_memory_mb,
            available_memory_mb: profile.memory_available_mb,
            required_storage_gb,
            available_storage_gb: profile.storage_available_gb,
            sufficient,
            reason,
        }
    }

    /// Capability readiness for an opportunity (§3.2 SHOULD-list): the
    /// category-weighted mean over the capability comparison — sufficient
    /// capabilities count 1.0, uncertain 0.75, insufficient 0.25, and
    /// unavailable 0.0. An opportunity requiring no capabilities is fully
    /// ready (1.0), mirroring the evaluator's capability_readiness model.
    fn capability_readiness(&self, caps: &capability::CapabilityComparison) -> f32 {
        let total = caps.sufficient.len()
            + caps.uncertain.len()
            + caps.insufficient.len()
            + caps.unavailable.len();
        if total == 0 {
            return 1.0;
        }
        let weighted = caps.sufficient.len() as f32
            + caps.uncertain.len() as f32 * 0.75
            + caps.insufficient.len() as f32 * 0.25;
        (weighted / total as f32).clamp(0.0, 1.0)
    }

    /// Probability of successful completion (§3.2 SHOULD-list): a monotonic
    /// combination of the assessed risk score and capability readiness that
    /// mirrors the evaluator's established Fix 18i model —
    /// `(1 - risk) * 0.5 + readiness * 0.5`, clamped to [0, 1]. Both inputs
    /// are computed from real assessment state (risk_check and
    /// compare_capabilities), never from a constant.
    fn probability_of_success(
        &self,
        risk_score: f32,
        caps: &capability::CapabilityComparison,
    ) -> f32 {
        let readiness = self.capability_readiness(caps);
        let risk_factor = (1.0 - risk_score.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        (risk_factor * 0.5 + readiness * 0.5).clamp(0.0, 1.0)
    }

    /// Learning value (§3.2 SHOULD-list): derived from the opportunity's
    /// genuine learning signals — the capability-gap fraction (insufficient +
    /// unavailable over all required capabilities), the uncertainty fraction,
    /// and novelty (1 - compatibility with current objectives). The 0.1 floor
    /// is required: select_objective starts at best_priority = 0.0 and selects
    /// only goals with computed_priority > best_priority, and compute_priority
    /// multiplies by goal.learning_value — a 0.0 learning value would starve
    /// the goal forever.
    fn learning_value(&self, caps: &capability::CapabilityComparison, compatibility: f32) -> f32 {
        let total = caps.sufficient.len()
            + caps.uncertain.len()
            + caps.insufficient.len()
            + caps.unavailable.len();
        let denominator = total.max(1) as f32;
        let gap_fraction = (caps.insufficient.len() + caps.unavailable.len()) as f32 / denominator;
        let uncertainty_fraction = caps.uncertain.len() as f32 / denominator;
        let novelty = (1.0 - compatibility.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        (0.1 + 0.3 * gap_fraction + 0.2 * uncertainty_fraction + 0.4 * novelty).clamp(0.0, 1.0)
    }

    /// Compatibility with current objectives (§3.2 SHOULD-list): the fraction
    /// of the opportunity's required capabilities that at least one non-terminal
    /// queued goal already pursues. High overlap means the opportunity aligns
    /// with (and can synergize with) existing work; zero overlap means novel.
    fn compatibility_score(&self, opportunity: &Opportunity, current_goals: &[AgentGoal]) -> f32 {
        if opportunity.required_capabilities.is_empty() || current_goals.is_empty() {
            // Nothing to compare against — neutrally compatible.
            return 1.0;
        }
        let matched = opportunity
            .required_capabilities
            .iter()
            .filter(|cap| {
                let key = cap.key();
                current_goals.iter().any(|goal| {
                    !goal.status.is_terminal()
                        && goal.required_capabilities.iter().any(|c| c == &key)
                })
            })
            .count();
        (matched as f32 / opportunity.required_capabilities.len() as f32).clamp(0.0, 1.0)
    }

    /// Process an opportunity through the full pipeline.
    /// `current_goals` is the live objective-queue snapshot used to compute the
    /// §3.2 "compatibility with current objectives" score.
    pub fn process(
        &self,
        opp: &Opportunity,
        registry: &capability::CapabilityRegistry,
        current_goals: &[AgentGoal],
    ) -> IntakeResult {
        // T12.7: parse — already done (raw -> Opportunity)
        let mut understood = self.understand(opp);
        self.estimate(&mut understood);
        // T12.10: capability_check
        let cap_ids: Vec<capability::CapabilityId> = understood.required_capabilities.clone();
        let cap_compare = registry.compare_capabilities(&cap_ids);
        // T12.11: resource_check — assumed OK if no specific system pressure
        // T12.12: risk_check — based on capability gaps
        let has_gap = !cap_compare.insufficient.is_empty() || !cap_compare.unavailable.is_empty();
        let resource_assessment = self.resource_check(&understood);
        let sufficient_resources = resource_assessment.sufficient;
        let risk_assessment = self.risk_check(&understood, &cap_compare, &resource_assessment);
        let acceptable_risk = risk_assessment.acceptable;
        let value_assessment = self.value_check(&understood);
        let value_ratio = value_assessment.value_ratio;
        let worthwhile = value_assessment.worthwhile;
        let (decision, decision_reason) = self.decide(
            &understood,
            has_gap,
            sufficient_resources,
            &risk_assessment,
            &value_assessment,
        );
        let compatibility = self.compatibility_score(&understood, current_goals);
        // §3.2 SHOULD-list: probability of successful completion and learning
        // value, both derived from the real assessment inputs computed above
        // (risk score, capability comparison, compatibility) — never constants.
        let probability = self.probability_of_success(risk_assessment.score, &cap_compare);
        let learning = self.learning_value(&cap_compare, compatibility);
        IntakeResult {
            opportunity_id: understood.id.clone(),
            opportunity: understood,
            capability_comparison: cap_compare,
            resource_assessment,
            risk_assessment,
            value_assessment,
            decision,
            reason: format!(
                "{}; value_ratio={:.2}, worthwhile={}, has_capability_gap={}, resources_sufficient={}, risk_acceptable={}, compatibility={:.2}, probability_of_success={:.2}, learning_value={:.2}",
                decision_reason,
                value_ratio,
                worthwhile,
                has_gap,
                sufficient_resources,
                acceptable_risk,
                compatibility,
                probability,
                learning
            ),
            compatibility,
            probability_of_success: probability,
            learning_value: learning,
        }
    }
}

impl Default for OpportunityIntake {
    fn default() -> Self {
        Self::new()
    }
}

/// Active reference to opportunity intake contracts (§17 / T-COO-48).
/// Convert an intake result into an objective queue goal (§17 / T-COO-48).
/// Wired so that accepted/deferred opportunities become queue entries.
impl OpportunityIntake {
    /// Convert an `IntakeResult` into an `AgentGoal` for the objective queue.
    /// Only produces a goal when the decision is `Accept` or `Defer`.
    /// `existing_goals` is the live queue snapshot used to derive dependencies
    /// (Fix 18i / §3.2): an opportunity goal depends on every non-terminal
    /// queued goal that pursues at least one of the same capabilities, so
    /// related work completes in a coherent order instead of racing.
    pub fn intake_result_to_goal(
        result: &IntakeResult,
        existing_goals: &[AgentGoal],
    ) -> Option<AgentGoal> {
        let status = match result.decision {
            IntakeDecision::Accept => GoalStatus::Queued,
            IntakeDecision::Defer => GoalStatus::Deferred,
            IntakeDecision::Reject => return None,
        };
        let dependencies: Vec<String> = existing_goals
            .iter()
            .filter(|goal| goal.id != result.opportunity_id && !goal.status.is_terminal())
            .filter(|goal| {
                result.opportunity.required_capabilities.iter().any(|cap| {
                    let key = cap.key();
                    goal.required_capabilities.iter().any(|c| c == &key)
                })
            })
            .map(|goal| goal.id.clone())
            .collect();
        Some(AgentGoal {
            id: result.opportunity_id.clone(),
            title: result.opportunity.title.clone(),
            description: format!(
                "Opportunity intake: {} (decision={:?}, reason={})",
                result.opportunity.title, result.decision, result.reason
            ),
            status,
            priority: 0.6,
            source: ObjectiveSource::ExternalOpportunity,
            expected_value: result.opportunity.expected_value,
            risk: result.risk_assessment.score,
            learning_value: result.learning_value,
            probability_of_success: result.probability_of_success,
            required_capabilities: result
                .opportunity
                .required_capabilities
                .iter()
                .map(|c| c.key())
                .collect(),
            dependencies,
            deadline: result.opportunity.deadline,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            ..Default::default()
        })
    }
}
