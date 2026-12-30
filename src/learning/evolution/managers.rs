//! Evolution managers: FullEvolutionManager and EvolutionManager.

use std::collections::VecDeque;

use super::candidates::ImprovementCandidate;
use super::records::{
    ArchitectureEvolutionRecord, GraphEvolutionRecord, MemoryEvolutionRecord, SkillEvolutionRecord,
    WorkflowEvolutionRecord,
};
use super::types::{EvolutionLadder, ImprovementPipeline};

/// Full evolution manager with comprehensive tracking.
#[derive(Debug, Clone)]
pub struct FullEvolutionManager {
    /// Pending improvement candidates.
    pub candidates: Vec<ImprovementCandidate>,
    /// Current evolution ladder stage.
    pub ladder_stage: EvolutionLadder,
    /// Current improvement pipeline stage.
    pub pipeline_stage: ImprovementPipeline,
    /// Recorded skill evolution changes.
    pub skill_evolutions: Vec<SkillEvolutionRecord>,
    /// Recorded workflow evolution changes.
    pub workflow_evolutions: Vec<WorkflowEvolutionRecord>,
    /// Recorded memory evolution changes.
    pub memory_evolutions: Vec<MemoryEvolutionRecord>,
    /// Recorded graph evolution changes.
    pub graph_evolutions: Vec<GraphEvolutionRecord>,
    /// Recorded architecture evolution changes.
    pub architecture_evolutions: Vec<ArchitectureEvolutionRecord>,
    /// Evolution memory for tracking history.
    pub evolution_memory: Vec<String>,
    /// Pending experiment queue.
    pub experiments: VecDeque<String>,
    /// Evolution history log.
    pub history: Vec<String>,
}

impl FullEvolutionManager {
    /// Create a new full evolution manager.
    pub fn new() -> Self {
        Self {
            candidates: Vec::new(),
            ladder_stage: EvolutionLadder::default(),
            pipeline_stage: ImprovementPipeline::Observation,
            skill_evolutions: Vec::new(),
            workflow_evolutions: Vec::new(),
            memory_evolutions: Vec::new(),
            graph_evolutions: Vec::new(),
            architecture_evolutions: Vec::new(),
            evolution_memory: Vec::new(),
            experiments: VecDeque::new(),
            history: Vec::new(),
        }
    }

    /// Propose an improvement candidate.
    pub fn propose(&mut self, observation: &str, hypothesis: &str) {
        let candidate = ImprovementCandidate::new(observation, hypothesis);
        self.candidates.push(candidate);
        self.history
            .push(format!("Proposed candidate for: {}", observation));
    }

    /// Evaluate all candidates and update ladder stage.
    pub fn evaluate_full(&mut self) {
        for candidate in &self.candidates {
            if candidate.confidence > 0.7 {
                self.ladder_stage = EvolutionLadder::Evolution;
                self.pipeline_stage = ImprovementPipeline::Experimentation;
            } else if candidate.confidence > 0.4 {
                self.ladder_stage = EvolutionLadder::Adaptation;
                self.pipeline_stage = ImprovementPipeline::HypothesisTesting;
            }
        }
    }

    /// Run the full evolution process.
    pub fn run_full_evolution(&mut self) {
        self.evaluate_full();
        self.history.push(format!(
            "Evolution run: ladder={}, pipeline={}",
            self.ladder_stage.label(),
            self.pipeline_stage.label()
        ));
    }

    /// Get pending candidates.
    pub fn get_candidates(&self) -> &[ImprovementCandidate] {
        &self.candidates
    }

    /// Get evolution history.
    pub fn get_history(&self) -> &[String] {
        &self.history
    }

    /// Get current ladder stage.
    pub fn ladder_stage(&self) -> &EvolutionLadder {
        &self.ladder_stage
    }

    /// Get current pipeline stage.
    pub fn pipeline_stage(&self) -> &ImprovementPipeline {
        &self.pipeline_stage
    }

    /// Record a skill evolution.
    pub fn record_skill_evolution(&mut self, skill_id: &str, improvement: &str) {
        let record = SkillEvolutionRecord::new(skill_id, improvement);
        self.skill_evolutions.push(record);
    }

    /// Record a workflow evolution.
    pub fn record_workflow_evolution(&mut self, workflow_id: &str, evolution: &str) {
        let record = WorkflowEvolutionRecord::new(workflow_id, evolution);
        self.workflow_evolutions.push(record);
    }

    /// Record a memory evolution.
    pub fn record_memory_evolution(&mut self, memory_id: &str, evolution: &str) {
        let record = MemoryEvolutionRecord::new(memory_id, evolution);
        self.memory_evolutions.push(record);
    }

    /// Record a graph evolution.
    pub fn record_graph_evolution(&mut self, graph_id: &str, evolution: &str) {
        let record = GraphEvolutionRecord::new(graph_id, evolution);
        self.graph_evolutions.push(record);
    }

    /// Record an architecture evolution.
    pub fn record_architecture_evolution(&mut self, component_id: &str, evolution: &str) {
        let record = ArchitectureEvolutionRecord::new(component_id, evolution);
        self.architecture_evolutions.push(record);
    }

    /// Record evolution memory.
    pub fn record_evolution_memory(&mut self, candidate_id: &str, stage: &str, outcome: &str) {
        self.evolution_memory
            .push(format!("{}: {} -> {}", candidate_id, stage, outcome));
    }

    /// Record an experiment.
    pub fn record_experiment(&mut self, experiment_id: &str) {
        self.experiments.push_back(experiment_id.to_string());
    }

    /// Get skill evolution count.
    pub fn skill_evolution_count(&self) -> usize {
        self.skill_evolutions.len()
    }

    /// Get workflow evolution count.
    pub fn workflow_evolution_count(&self) -> usize {
        self.workflow_evolutions.len()
    }

    /// Get memory evolution count.
    pub fn memory_evolution_count(&self) -> usize {
        self.memory_evolutions.len()
    }

    /// Get graph evolution count.
    pub fn graph_evolution_count(&self) -> usize {
        self.graph_evolutions.len()
    }

    /// Get architecture evolution count.
    pub fn architecture_evolution_count(&self) -> usize {
        self.architecture_evolutions.len()
    }

    /// Get evolution memory count.
    pub fn evolution_memory_count(&self) -> usize {
        self.evolution_memory.len()
    }

    /// Get experiment count.
    pub fn experiment_count(&self) -> usize {
        self.experiments.len()
    }
}

impl Default for FullEvolutionManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Lightweight evolution manager for simple use cases.
#[derive(Debug, Clone)]
pub struct EvolutionManager {
    /// Pending improvement candidates.
    pub candidates: Vec<ImprovementCandidate>,
    /// Evolution history.
    pub history: Vec<String>,
}

impl EvolutionManager {
    /// Create a new evolution manager.
    pub fn new() -> Self {
        Self {
            candidates: Vec::new(),
            history: Vec::new(),
        }
    }

    /// Propose an improvement candidate.
    pub fn propose_candidate(&mut self, observation: &str, hypothesis: &str) {
        let candidate = ImprovementCandidate::new(observation, hypothesis);
        self.candidates.push(candidate);
        self.history
            .push(format!("Candidate proposed: {}", observation));
    }

    /// Evaluate candidates and return accepted ones.
    pub fn evaluate_candidates(&self) -> Vec<&ImprovementCandidate> {
        self.candidates
            .iter()
            .filter(|c| c.confidence > 0.5)
            .collect()
    }

    /// Accept a candidate by ID.
    pub fn accept_candidate(&mut self, candidate_id: &str) -> bool {
        if let Some(candidate) = self.candidates.iter_mut().find(|c| c.id == candidate_id) {
            candidate.set_status("accepted");
            self.history
                .push(format!("Accepted candidate: {}", candidate_id));
            true
        } else {
            false
        }
    }

    /// Reject a candidate by ID.
    pub fn reject_candidate(&mut self, candidate_id: &str) -> bool {
        if let Some(candidate) = self.candidates.iter_mut().find(|c| c.id == candidate_id) {
            candidate.set_status("rejected");
            self.history
                .push(format!("Rejected candidate: {}", candidate_id));
            true
        } else {
            false
        }
    }

    /// Get evolution history.
    pub fn get_history(&self) -> &[String] {
        &self.history
    }

    /// Get pending candidates.
    pub fn pending_candidates(&self) -> &[ImprovementCandidate] {
        &self.candidates
    }
}

impl Default for EvolutionManager {
    fn default() -> Self {
        Self::new()
    }
}
