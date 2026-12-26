// /src/CoObOpLoop/opportunity/types.rs
// External opportunity intake for the CoObOpLoop system (§17).
//
// Per CoObOpLoop.md §17: external opportunities are optional.
// Adapters use public search URLs (no API keys required) to discover
// opportunities. When reqwest is not available (no http feature),
// adapters return empty rather than fabricating data.

use crate::scheduler::cooboploop::capability;
use serde::{Deserialize, Serialize};

/// External source type for an opportunity (§17).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExternalSource {
    Fiverr,
    Upwork,
    GitHubIssues,
    Other(String),
}

/// Opportunity struct (§17 / T12.1).
#[derive(Clone, Serialize, Deserialize)]
pub struct Opportunity {
    pub id: String,
    pub title: String,
    pub source_type: ExternalSource,
    pub requirements: Vec<String>,
    pub expected_effort: f32,
    pub required_capabilities: Vec<capability::CapabilityId>,
    pub expected_value: f32,
    pub deadline: Option<chrono::DateTime<chrono::Utc>>,
}

impl std::fmt::Display for Opportunity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Opportunity({}, {})", self.id, self.title)
    }
}

/// Adapters use public search URLs with no API keys required.
/// Per CoObOpLoop.md §17: only genuinely detected objectives SHALL enter the queue.
/// Intake decision (§17).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum IntakeDecision {
    Accept,
    Reject,
    Defer,
}

/// Intake result.
#[derive(Clone, Serialize, Deserialize)]
pub struct IntakeResult {
    pub opportunity_id: String,
    pub opportunity: Opportunity,
    pub capability_comparison: capability::CapabilityComparison,
    pub resource_assessment: ResourceAssessment,
    pub risk_assessment: RiskAssessment,
    pub value_assessment: ValueAssessment,
    pub decision: IntakeDecision,
    pub reason: String,
    /// Compatibility with current objectives (CoObOpLoop.md §3.2 SHOULD-list):
    /// fraction of the opportunity's required capabilities already pursued by
    /// non-terminal queued goals. 1.0 = nothing to conflict with.
    pub compatibility: f32,
    /// Probability of successful completion (CoObOpLoop.md §3.2 SHOULD-list):
    /// monotonic blend of the assessed risk score and capability readiness
    /// computed during intake (see OpportunityIntake::probability_of_success).
    pub probability_of_success: f32,
    /// Learning value (CoObOpLoop.md §3.2 SHOULD-list): derived from the
    /// opportunity's genuine learning signals — capability-gap fraction,
    /// uncertainty fraction, and novelty against current objectives (see
    /// OpportunityIntake::learning_value). Never a hardcoded constant.
    pub learning_value: f32,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ResourceAssessment {
    pub required_memory_mb: u64,
    pub available_memory_mb: u64,
    pub required_storage_gb: f64,
    pub available_storage_gb: f64,
    pub sufficient: bool,
    pub reason: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RiskAssessment {
    pub score: f32,
    pub factors: Vec<String>,
    pub acceptable: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ValueAssessment {
    pub expected_value: f32,
    pub expected_effort: f32,
    pub value_ratio: f32,
    pub worthwhile: bool,
}
