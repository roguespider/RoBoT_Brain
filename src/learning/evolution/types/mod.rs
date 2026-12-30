//! Evolution types: enums for stages, ladders, and pipeline.

/// Evolution stages per Architecture Chapter 26.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EvolutionStage {
    /// Experience collection stage.
    Experience,
    /// Candidate generation stage.
    Candidate,
    /// Hypothesis formulation stage.
    #[default]
    Hypothesis,
    /// Experimentation stage.
    Experiment,
    /// Skill evolution stage.
    SkillEvolution,
    /// Workflow evolution stage.
    WorkflowEvolution,
    /// Memory evolution stage.
    MemoryEvolution,
    /// Graph evolution stage.
    GraphEvolution,
    /// Consolidation stage.
    Consolidation,
}

/// The Evolution Ladder — stages of controlled system evolution.
/// Per Architecture §26.3 (The Evolution Ladder).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum EvolutionLadder {
    /// Basic learning from experience.
    Learning,
    /// Behavioral adaptation.
    Adaptation,
    /// Systematic evolution.
    Evolution,
    /// Knowledge consolidation.
    #[default]
    Consolidation,
}

impl EvolutionLadder {
    /// Return the ladder stage label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Learning => "Learning",
            Self::Adaptation => "Adaptation",
            Self::Evolution => "Evolution",
            Self::Consolidation => "Consolidation",
        }
    }
}

/// The Improvement Pipeline — stages of evolution processing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ImprovementPipeline {
    /// Raw observation of experience.
    Observation,
    /// Analysis of observations to form candidates.
    CandidateGeneration,
    /// Testing hypotheses against evidence.
    HypothesisTesting,
    /// Running controlled experiments.
    Experimentation,
    /// Evolving skill capabilities.
    SkillEvolution,
    /// Evolving workflow efficiency.
    WorkflowEvolution,
    /// Evolving memory organization.
    MemoryEvolution,
    /// Evolving knowledge graph structure.
    GraphEvolution,
    /// Evolving architecture complexity.
    ArchitectureEvolution,
    /// Final consolidation of changes.
    Consolidation,
}

impl ImprovementPipeline {
    /// Return the pipeline stage label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Observation => "Observation",
            Self::CandidateGeneration => "CandidateGeneration",
            Self::HypothesisTesting => "HypothesisTesting",
            Self::Experimentation => "Experimentation",
            Self::SkillEvolution => "SkillEvolution",
            Self::WorkflowEvolution => "WorkflowEvolution",
            Self::MemoryEvolution => "MemoryEvolution",
            Self::GraphEvolution => "GraphEvolution",
            Self::ArchitectureEvolution => "ArchitectureEvolution",
            Self::Consolidation => "Consolidation",
        }
    }
}
