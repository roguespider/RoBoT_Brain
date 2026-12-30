//! Evolution record structs for tracking changes.

/// Record of a skill evolution change.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillEvolutionRecord {
    /// Skill identifier.
    pub skill_id: String,
    /// Description of the improvement.
    pub improvement: String,
    /// Number of supporting evidence items.
    pub evidence_count: u32,
    /// Change in success rate.
    pub success_rate_change: f32,
    /// Timestamp when applied.
    pub applied_at: i64,
}

impl SkillEvolutionRecord {
    /// Create a new skill evolution record.
    pub fn new(skill_id: &str, improvement: &str) -> Self {
        Self {
            skill_id: skill_id.to_string(),
            improvement: improvement.to_string(),
            evidence_count: 0,
            success_rate_change: 0.0,
            applied_at: chrono::Utc::now().timestamp(),
        }
    }

    /// Update the record with evidence and success rate.
    pub fn update(&mut self, evidence_count: u32, success_rate_change: f32) {
        self.evidence_count = evidence_count;
        self.success_rate_change = success_rate_change;
    }
}

/// Record of a workflow evolution change.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowEvolutionRecord {
    /// Workflow identifier.
    pub workflow_id: String,
    /// Description of the evolution.
    pub evolution: String,
    /// Measured performance improvement percentage.
    pub performance_improvement: f32,
    /// Timestamp when applied.
    pub applied_at: i64,
}

impl WorkflowEvolutionRecord {
    /// Create a new workflow evolution record.
    pub fn new(workflow_id: &str, evolution: &str) -> Self {
        Self {
            workflow_id: workflow_id.to_string(),
            evolution: evolution.to_string(),
            performance_improvement: 0.0,
            applied_at: chrono::Utc::now().timestamp(),
        }
    }

    /// Update the performance improvement metric.
    pub fn update_performance(&mut self, improvement: f32) {
        self.performance_improvement = improvement;
    }
}

/// Record of a memory evolution change.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryEvolutionRecord {
    /// Memory identifier.
    pub memory_id: String,
    /// Description of the evolution.
    pub evolution: String,
    /// Change in confidence score.
    pub confidence_change: f32,
    /// Timestamp when applied.
    pub applied_at: i64,
}

impl MemoryEvolutionRecord {
    /// Create a new memory evolution record.
    pub fn new(memory_id: &str, evolution: &str) -> Self {
        Self {
            memory_id: memory_id.to_string(),
            evolution: evolution.to_string(),
            confidence_change: 0.0,
            applied_at: chrono::Utc::now().timestamp(),
        }
    }

    /// Update the confidence change metric.
    pub fn update_confidence(&mut self, change: f32) {
        self.confidence_change = change;
    }
}

/// Record of a knowledge graph evolution change.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphEvolutionRecord {
    /// Graph identifier.
    pub graph_id: String,
    /// Description of the evolution.
    pub evolution: String,
    /// New relationships added.
    pub new_relationships: Vec<String>,
    /// Timestamp when applied.
    pub applied_at: i64,
}

impl GraphEvolutionRecord {
    /// Create a new graph evolution record.
    pub fn new(graph_id: &str, evolution: &str) -> Self {
        Self {
            graph_id: graph_id.to_string(),
            evolution: evolution.to_string(),
            new_relationships: Vec::new(),
            applied_at: chrono::Utc::now().timestamp(),
        }
    }

    /// Update the new relationships list.
    pub fn update_relationships(&mut self, relationships: Vec<String>) {
        self.new_relationships = relationships;
    }
}

/// Record of an architecture evolution change.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchitectureEvolutionRecord {
    /// Component identifier.
    pub component_id: String,
    /// Description of the evolution.
    pub evolution: String,
    /// Change in complexity score.
    pub complexity_change: f32,
    /// Timestamp when applied.
    pub applied_at: i64,
}

impl ArchitectureEvolutionRecord {
    /// Create a new architecture evolution record.
    pub fn new(component_id: &str, evolution: &str) -> Self {
        Self {
            component_id: component_id.to_string(),
            evolution: evolution.to_string(),
            complexity_change: 0.0,
            applied_at: chrono::Utc::now().timestamp(),
        }
    }

    /// Update the complexity change metric.
    pub fn update_complexity(&mut self, change: f32) {
        self.complexity_change = change;
    }
}

/// Record of evolution memory for tracking evolution history.
#[derive(Debug, Clone, PartialEq)]
pub struct EvolutionMemoryRecord {
    /// Record identifier.
    pub id: String,
    /// Associated candidate ID.
    pub candidate_id: String,
    /// Evolution stage when recorded.
    pub stage: String,
    /// Outcome of the evolution step.
    pub outcome: String,
    /// Supporting evidence.
    pub evidence: Vec<String>,
    /// Timestamp when recorded.
    pub timestamp: i64,
}

impl EvolutionMemoryRecord {
    /// Create a new evolution memory record.
    pub fn new(candidate_id: &str, stage: &str, outcome: &str) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            candidate_id: candidate_id.to_string(),
            stage: stage.to_string(),
            outcome: outcome.to_string(),
            evidence: Vec::new(),
            timestamp: chrono::Utc::now().timestamp(),
        }
    }

    /// Add supporting evidence.
    pub fn add_evidence(&mut self, evidence: &str) {
        self.evidence.push(evidence.to_string());
    }
}
