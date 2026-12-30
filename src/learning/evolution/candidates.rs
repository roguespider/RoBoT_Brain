//! Improvement candidates and controlled experiments.

/// An improvement candidate tracking a proposed change.
#[derive(Debug, Clone, PartialEq)]
pub struct ImprovementCandidate {
    /// Candidate identifier.
    pub id: String,
    /// Observation that triggered the candidate.
    pub observation: String,
    /// Hypothesis for improvement.
    pub hypothesis: String,
    /// Evidence supporting the hypothesis.
    pub evidence: Vec<String>,
    /// Confidence score (0.0-1.0).
    pub confidence: f32,
    /// Status (proposed, testing, accepted, rejected).
    pub status: String,
    /// Timestamp.
    pub timestamp: i64,
}

impl ImprovementCandidate {
    /// Create a new candidate.
    pub fn new(observation: &str, hypothesis: &str) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            observation: observation.to_string(),
            hypothesis: hypothesis.to_string(),
            evidence: Vec::new(),
            confidence: 0.0,
            status: "proposed".to_string(),
            timestamp: chrono::Utc::now().timestamp(),
        }
    }

    /// Add evidence.
    pub fn add_evidence(&mut self, evidence: &str) {
        self.evidence.push(evidence.to_string());
    }

    /// Set confidence.
    pub fn set_confidence(&mut self, confidence: f32) {
        self.confidence = confidence;
    }

    /// Update status.
    pub fn set_status(&mut self, status: &str) {
        self.status = status.to_string();
    }
}

/// A controlled experiment for testing evolution hypotheses.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlledExperiment {
    /// Experiment identifier.
    pub experiment_id: String,
    /// Hypothesis being tested.
    pub hypothesis: String,
    /// Expected outcome of the experiment.
    pub expected_outcome: String,
    /// Actual outcome after execution.
    pub actual_outcome: String,
    /// Whether the experiment succeeded.
    pub success: bool,
    /// Supporting evidence.
    pub evidence: Vec<String>,
    /// Timestamp when created.
    pub timestamp: i64,
}

impl ControlledExperiment {
    /// Create a new controlled experiment.
    pub fn new(hypothesis: &str, expected_outcome: &str) -> Self {
        Self {
            experiment_id: uuid::Uuid::new_v4().to_string(),
            hypothesis: hypothesis.to_string(),
            expected_outcome: expected_outcome.to_string(),
            actual_outcome: String::new(),
            success: false,
            evidence: Vec::new(),
            timestamp: chrono::Utc::now().timestamp(),
        }
    }

    /// Record the outcome after experiment execution.
    pub fn record_outcome(&mut self, actual_outcome: &str, success: bool) {
        self.actual_outcome = actual_outcome.to_string();
        self.success = success;
    }

    /// Add supporting evidence.
    pub fn add_evidence(&mut self, evidence: &str) {
        self.evidence.push(evidence.to_string());
    }
}
