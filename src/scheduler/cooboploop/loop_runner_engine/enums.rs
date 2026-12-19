//! Enumerations for the LoopRunner module.

/// Stage of the loop cycle.
#[derive(Clone, PartialEq, Eq)]
pub enum LoopStage {
    ObserveState,
    CollectObjectives,
    EvaluateQueue,
    SelectObjective,
    Plan,
    Execute,
    Verify,
    RecordExperience,
    UpdateKnowledge,
    Reflect,
    EvaluateCurrentState,
    GenerateNewObjectives,
}

/// Architecture-level stages in the continuous cognitive cycle (§20).
#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CognitiveCycleStage {
    Observe,
    Evaluate,
    Prioritize,
    Plan,
    Execute,
    Verify,
    Learn,
    Reflect,
    FindNextObjective,
}

impl std::fmt::Debug for CognitiveCycleStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CognitiveCycleStage::Observe => write!(f, "Observe"),
            CognitiveCycleStage::Evaluate => write!(f, "Evaluate"),
            CognitiveCycleStage::Prioritize => write!(f, "Prioritize"),
            CognitiveCycleStage::Plan => write!(f, "Plan"),
            CognitiveCycleStage::Execute => write!(f, "Execute"),
            CognitiveCycleStage::Verify => write!(f, "Verify"),
            CognitiveCycleStage::Learn => write!(f, "Learn"),
            CognitiveCycleStage::Reflect => write!(f, "Reflect"),
            CognitiveCycleStage::FindNextObjective => write!(f, "FindNextObjective"),
        }
    }
}

impl LoopStage {
    /// Map a concrete loop stage onto its architecture-level cognitive stage
    /// (CoObOpLoop.md §7 OBSERVE-EVALUATE-... pipeline). Fix 18d: the previous
    /// mapping was shifted by one stage from CollectObjectives onward (e.g. Plan
    /// reported as Execute); each stage now maps to its semantic counterpart.
    pub fn cognitive_cycle_stage(&self) -> CognitiveCycleStage {
        match self {
            LoopStage::ObserveState => CognitiveCycleStage::Observe,
            LoopStage::CollectObjectives => CognitiveCycleStage::FindNextObjective,
            LoopStage::EvaluateQueue => CognitiveCycleStage::Evaluate,
            LoopStage::SelectObjective => CognitiveCycleStage::Prioritize,
            LoopStage::Plan => CognitiveCycleStage::Plan,
            LoopStage::Execute => CognitiveCycleStage::Execute,
            LoopStage::Verify => CognitiveCycleStage::Verify,
            LoopStage::RecordExperience => CognitiveCycleStage::Learn,
            LoopStage::UpdateKnowledge => CognitiveCycleStage::Learn,
            LoopStage::Reflect => CognitiveCycleStage::Reflect,
            LoopStage::EvaluateCurrentState => CognitiveCycleStage::Evaluate,
            LoopStage::GenerateNewObjectives => CognitiveCycleStage::FindNextObjective,
        }
    }
}

impl std::fmt::Debug for LoopStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoopStage::ObserveState => write!(f, "ObserveState"),
            LoopStage::CollectObjectives => write!(f, "CollectObjectives"),
            LoopStage::EvaluateQueue => write!(f, "EvaluateQueue"),
            LoopStage::SelectObjective => write!(f, "SelectObjective"),
            LoopStage::Plan => write!(f, "Plan"),
            LoopStage::Execute => write!(f, "Execute"),
            LoopStage::Verify => write!(f, "Verify"),
            LoopStage::RecordExperience => write!(f, "RecordExperience"),
            LoopStage::UpdateKnowledge => write!(f, "UpdateKnowledge"),
            LoopStage::Reflect => write!(f, "Reflect"),
            LoopStage::EvaluateCurrentState => write!(f, "EvaluateCurrentState"),
            LoopStage::GenerateNewObjectives => write!(f, "GenerateNewObjectives"),
        }
    }
}

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CyclePhase {
    Observe,
    FindNextObjective,
    Wait,
}

impl std::fmt::Debug for CyclePhase {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Observe => formatter.write_str("Observe"),
            Self::FindNextObjective => formatter.write_str("FindNextObjective"),
            Self::Wait => formatter.write_str("Wait"),
        }
    }
}
