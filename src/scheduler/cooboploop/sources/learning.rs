//! Learning objective source provider (§3.4).
//!
//! Per CoObOpLoop.md §3.4, learning objectives detect four categories:
//! 1. Repeated failures — "I repeatedly fail when handling X"
//! 2. Insufficient understanding — "I do not understand this dependency sufficiently"
//! 3. Repeated human intervention — "Three previous tasks required human intervention at the same stage"
//! 4. Capability gaps — world model entities flagged as needing improvement

use super::super::queue::{AgentGoal, GoalStatus};
use super::helpers::resolve_db_path;
use super::types::{LearningTrigger, ObjectiveSource};
use std::path::Path;
use std::sync::Arc;

/// Learning objective source provider (§3.4).
#[derive(Default)]
pub struct LearningObjectiveSource {
    /// Optional reference to world model for capability gap detection.
    pub world_model: Option<Arc<crate::knowledge::world_model::store::WorldModel>>,
    /// Optional reference to knowledge store for insufficient-understanding detection.
    pub knowledge_store: Option<Arc<crate::knowledge::KnowledgeStore>>,
    /// Optional shared research manager (G6 / §11): when insufficient
    /// understanding is detected, a TechnologyInvestigation research
    /// objective is raised through this manager.
    pub research_manager:
        Option<Arc<std::sync::Mutex<crate::scheduler::cooboploop::research::ResearchManager>>>,
}

impl LearningObjectiveSource {
    /// Create a new LearningObjectiveSource with empty store references.
    /// Stores can be populated later via `with_world_model()` / `with_knowledge_store()`.
    pub fn new() -> Self {
        Self {
            world_model: None,
            knowledge_store: None,
            research_manager: None,
        }
    }

    /// Inject a reference to the world model for enhanced discovery.
    pub fn with_world_model(
        mut self,
        world_model: Arc<crate::knowledge::world_model::store::WorldModel>,
    ) -> Self {
        self.world_model = Some(world_model);
        self
    }

    /// Inject a reference to the knowledge store for insufficient-understanding detection.
    pub fn with_knowledge_store(
        mut self,
        knowledge_store: Arc<crate::knowledge::KnowledgeStore>,
    ) -> Self {
        self.knowledge_store = Some(knowledge_store);
        self
    }
}

impl super::ObjectiveSourceProvider for LearningObjectiveSource {
    fn source_type(&self) -> ObjectiveSource {
        ObjectiveSource::LearningTarget
    }

    fn discover(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<AgentGoal>> + Send + '_>> {
        // Analyze experiences for repeated failures, insufficient understanding,
        // repeated human intervention, capability gaps to generate learning objectives.
        // Per CoObOpLoop.md §3.4: RoBoT MAY generate objectives based on identified knowledge gaps.
        Box::pin(async move {
            let mut goals = Vec::new();

            // ------------------------------------------------------------------
            // 1. Repeated failures — "I repeatedly fail when handling X"
            // ------------------------------------------------------------------
            let db_path = resolve_db_path();
            if let Some(failed) = Self::check_repeated_failures(&db_path) {
                goals.extend(failed);
            }

            // ------------------------------------------------------------------
            // 2. Insufficient understanding — "I do not understand this
            //    dependency sufficiently"
            // ------------------------------------------------------------------
            if let Some(ref kstore) = self.knowledge_store
                && let Some(insufficient) = Self::check_insufficient_understanding(kstore)
            {
                // G6 (CoObOpLoop.md §11): insufficient understanding is a
                // TechnologyInvestigation condition — raise a first-class
                // research objective (stable topic dedupes across cycles).
                if !insufficient.is_empty() {
                    self.create_technology_investigation_objective(&insufficient);
                }
                goals.extend(insufficient);
            }

            // ------------------------------------------------------------------
            // 3. Repeated human intervention — "Three previous tasks required
            //    human intervention at the same stage"
            // ------------------------------------------------------------------
            if let Some(interventions) = Self::check_repeated_human_intervention(&db_path) {
                goals.extend(interventions);
            }

            // ------------------------------------------------------------------
            // 4. Capability gaps (§3.4: capability gaps)
            // ------------------------------------------------------------------
            Self::check_capability_gaps(&self.world_model, &mut goals).await;

            goals
        })
    }

    fn name(&self) -> &str {
        "learning"
    }

    /// G6 (CoObOpLoop.md §11): retain the shared research manager so
    /// discover() can raise TechnologyInvestigation research objectives.
    fn set_research_manager(
        &mut self,
        manager: Option<
            Arc<std::sync::Mutex<crate::scheduler::cooboploop::research::ResearchManager>>,
        >,
    ) {
        self.research_manager = manager;
    }

    /// Retain the shared knowledge store so discover() can detect insufficient
    /// understanding (§3.4 category 2). The capability registry and objective
    /// queue are signature-conformant parameters this provider holds no state
    /// for; they are logged so the injection stays observable.
    fn inject_shared_refs(
        &mut self,
        capability_registry: Option<
            Arc<std::sync::Mutex<crate::scheduler::cooboploop::capability::CapabilityRegistry>>,
        >,
        knowledge_store: Option<Arc<crate::knowledge::store::KnowledgeStore>>,
        objective_queue: Option<
            Arc<std::sync::Mutex<crate::scheduler::cooboploop::queue::ObjectiveQueue>>,
        >,
    ) {
        tracing::trace!(
            capability_registry_shared = capability_registry.is_some(),
            objective_queue_shared = objective_queue.is_some(),
            knowledge_store_shared = knowledge_store.is_some(),
            "LearningObjectiveSource: shared-reference injection observed; knowledge store retained"
        );
        self.knowledge_store = knowledge_store;
    }

    /// Retain the shared world model so discover() can detect capability gaps
    /// (§3.4 category 4: world-model entities flagged as needing improvement).
    fn set_world_model(
        &mut self,
        world_model: Option<Arc<crate::knowledge::world_model::store::WorldModel>>,
    ) {
        self.world_model = world_model;
    }
}

impl LearningObjectiveSource {
    // ---- helpers for discover() ----

    /// G6 (CoObOpLoop.md §11 L433-442): raise a TechnologyInvestigation
    /// research objective when insufficient-understanding detection fires.
    /// No-op when no research manager is wired (e.g. handler-side registry).
    fn create_technology_investigation_objective(&self, insufficient: &[AgentGoal]) {
        let Some(manager) = self.research_manager.as_ref() else {
            return;
        };
        let mut guard = match manager.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.create_objective(
            "insufficient-understanding".to_string(),
            crate::scheduler::cooboploop::research::ResearchTrigger::TechnologyInvestigation,
            crate::scheduler::cooboploop::research::PersistenceTarget::Both,
            format!(
                "Investigate {} knowledge item(s) with repeated application failures and low confidence",
                insufficient.len()
            ),
        );
    }

    /// Check experience_records for repeated failures.
    /// Per CoObOpLoop.md §3.4: "I repeatedly fail when handling X."
    fn check_repeated_failures(db_path: &Path) -> Option<Vec<AgentGoal>> {
        let mut goals = Vec::new();
        let conn = match rusqlite::Connection::open(db_path) {
            Ok(c) => c,
            Err(e) => {
                tracing::debug!("check_repeated_failures: open failed: {e}");
                return Some(goals);
            }
        };

        let sql = "SELECT COUNT(*) AS cnt, experience_type \
                   FROM experience_records \
                   WHERE final_outcome = 'failure' \
                   GROUP BY experience_type \
                   HAVING cnt >= 3";
        let mut stmt = match conn.prepare(sql) {
            Ok(s) => s,
            Err(e) => {
                tracing::debug!("check_repeated_failures: prepare failed: {e}");
                return Some(goals);
            }
        };
        let rows = match stmt.query_map([], |row| {
            let cnt: i64 = row.get(0)?;
            let exp_type: String = row.get(1)?;
            Ok((cnt, exp_type))
        }) {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_repeated_failures: query_map failed: {e}");
                return Some(goals);
            }
        };

        for row in rows {
            let (cnt, exp_type) = match row {
                Ok(r) => r,
                Err(e) => {
                    tracing::debug!("check_repeated_failures: row error: {e}");
                    continue;
                }
            };
            goals.push(AgentGoal {
                id: uuid::Uuid::new_v4().to_string(),
                title: format!("Repeated failures in {} ({cnt})", exp_type),
                description: format!(
                    "Experience analysis detected {} repeated failures in category '{}'. \
                     Pattern suggests knowledge gap requiring investigation.",
                    cnt, exp_type
                ),
                status: GoalStatus::Discovered,
                priority: 0.7,
                source: ObjectiveSource::LearningTarget,
                expected_value: 1.0,
                risk: 0.4,
                learning_value: 1.0,
                required_capabilities: vec!["learning".to_string(), "analysis".to_string()],
                dependencies: Vec::new(),
                deadline: None,
                execution_history: Vec::new(),
                completion_state: None,
                creation_timestamp: Some(chrono::Utc::now()),
                last_evaluation: None,
                ..Default::default()
            });
        }
        Some(goals)
    }

    /// Check knowledge store for low-confidence items with high failure counts.
    /// Per CoObOpLoop.md §3.4: "I do not understand this dependency sufficiently."
    fn check_insufficient_understanding(
        kstore: &Arc<crate::knowledge::KnowledgeStore>,
    ) -> Option<Vec<AgentGoal>> {
        let mut goals = Vec::new();
        let items = kstore.get_all();

        for item in items {
            let fail_count = item.failure_count;
            let overall = item.overall_confidence();

            if fail_count >= 2 && overall < 0.5 {
                goals.push(AgentGoal {
                    id: uuid::Uuid::new_v4().to_string(),
                    title: format!(
                        "Insufficient understanding: {} (confidence: {:.2}, failures: {})",
                        &item.statement[0..item
                            .statement
                            .char_indices()
                            .nth(60)
                            .map(|(i, _)| i)
                            .unwrap_or(item.statement.len())],
                        overall,
                        fail_count
                    ),
                    description: format!(
                        "Knowledge item '{}' has been applied {} times with failure, \
                         and overall confidence is only {:.2}. \
                         Insufficient understanding detected. \
                         Recommendation: research, re-verify, or suspend this knowledge.",
                        &item.statement[0..item
                            .statement
                            .char_indices()
                            .nth(80)
                            .map(|(i, _)| i)
                            .unwrap_or(item.statement.len())],
                        fail_count,
                        overall
                    ),
                    status: GoalStatus::Discovered,
                    priority: 0.75,
                    source: ObjectiveSource::LearningTarget,
                    expected_value: 1.0,
                    risk: 0.3,
                    learning_value: 1.0,
                    required_capabilities: vec!["research".to_string(), "analysis".to_string()],
                    dependencies: Vec::new(),
                    deadline: None,
                    execution_history: Vec::new(),
                    completion_state: None,
                    creation_timestamp: Some(chrono::Utc::now()),
                    last_evaluation: None,
                    ..Default::default()
                });
            }
        }
        Some(goals)
    }

    /// Check post_task_evaluations for repeated human intervention.
    /// Per CoObOpLoop.md §3.4: "Three previous tasks required human intervention \
    /// at the same stage."
    fn check_repeated_human_intervention(db_path: &Path) -> Option<Vec<AgentGoal>> {
        let mut goals = Vec::new();
        let conn = match rusqlite::Connection::open(db_path) {
            Ok(c) => c,
            Err(e) => {
                tracing::debug!("check_repeated_human_intervention: open failed: {e}");
                return Some(goals);
            }
        };

        let sql = "SELECT id, goal_id, capability_limitation, evaluated_at \
                   FROM post_task_evaluations \
                   WHERE did_succeed = 0 \
                     AND capability_limitation IS NOT NULL \
                     AND capability_limitation != ''";
        let mut stmt = match conn.prepare(sql) {
            Ok(s) => s,
            Err(e) => {
                tracing::debug!("check_repeated_human_intervention: prepare failed: {e}");
                return Some(goals);
            }
        };
        let rows = match stmt.query_map([], |row| {
            let id: i64 = row.get(0)?;
            let goal_id: String = row.get(1)?;
            let limitation: String = row.get(2)?;
            let evaluated_at: String = row.get(3)?;
            Ok((id, goal_id, limitation, evaluated_at))
        }) {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_repeated_human_intervention: query_map failed: {e}");
                return Some(goals);
            }
        };

        for row in rows {
            let (id, goal_id, limitation, evaluated_at) = match row {
                Ok(r) => r,
                Err(e) => {
                    tracing::debug!("check_repeated_human_intervention: row error: {e}");
                    continue;
                }
            };
            goals.push(AgentGoal {
                id: uuid::Uuid::new_v4().to_string(),
                title: format!(
                    "Human intervention needed: {} (goal: {})",
                    &limitation[0..limitation
                        .char_indices()
                        .nth(60)
                        .map(|(i, _)| i)
                        .unwrap_or(limitation.len())],
                    goal_id
                ),
                description: format!(
                    "Task evaluation #{} (goal: {}) required human intervention \
                     due to capability limitation: '{}'. Evaluated: {}. \
                     Recommendation: develop capability in '{}'.",
                    id,
                    goal_id,
                    &limitation[0..limitation
                        .char_indices()
                        .nth(80)
                        .map(|(i, _)| i)
                        .unwrap_or(limitation.len())],
                    evaluated_at,
                    &limitation[0..limitation
                        .char_indices()
                        .nth(40)
                        .map(|(i, _)| i)
                        .unwrap_or(limitation.len())]
                ),
                status: GoalStatus::Discovered,
                priority: 0.85,
                source: ObjectiveSource::LearningTarget,
                expected_value: 1.0,
                risk: 0.5,
                learning_value: 1.0,
                required_capabilities: vec!["capability_development".to_string()],
                dependencies: Vec::new(),
                deadline: None,
                execution_history: Vec::new(),
                completion_state: None,
                creation_timestamp: Some(chrono::Utc::now()),
                last_evaluation: None,
                ..Default::default()
            });
        }
        Some(goals)
    }

    /// Check world model for capability gaps (§3.4: capability gaps).
    /// Awaits the world model's async query directly — no blocking bridge —
    /// so capability-gap goals materialize in every runtime context instead
    /// of panicking ("Cannot start a runtime from within a runtime") or
    /// silently producing nothing.
    async fn check_capability_gaps(
        world_model: &Option<Arc<crate::knowledge::world_model::store::WorldModel>>,
        goals: &mut Vec<AgentGoal>,
    ) {
        if let Some(world_model) = world_model {
            let all_entities = world_model
                .entities_of_kind(crate::knowledge::world_model::types::EntityKind::Object)
                .await;
            for entity in all_entities {
                if let Some(needs_improvement) = entity.properties.get("needs_improvement")
                    && needs_improvement.eq_ignore_ascii_case("true")
                {
                    goals.push(AgentGoal {
                        id: uuid::Uuid::new_v4().to_string(),
                        title: format!(
                            "Capability gap: entity '{}' needs improvement",
                            entity.name
                        ),
                        description: format!(
                            "World model entity '{}' is flagged as needing improvement. \
                             Learning objective: develop capability to handle this entity type.",
                            entity.name
                        ),
                        status: GoalStatus::Discovered,
                        priority: 0.6,
                        source: ObjectiveSource::LearningTarget,
                        expected_value: 1.0,
                        risk: 0.3,
                        learning_value: 0.9,
                        required_capabilities: vec!["capability_development".to_string()],
                        dependencies: Vec::new(),
                        deadline: None,
                        execution_history: Vec::new(),
                        completion_state: None,
                        creation_timestamp: Some(chrono::Utc::now()),
                        last_evaluation: None,
                        ..Default::default()
                    });
                }
            }
        }
    }

    /// Create a sample goal from a LearningTrigger detail.
    pub fn sample_goal(detail: LearningTrigger, title: &str) -> AgentGoal {
        AgentGoal {
            id: uuid::Uuid::new_v4().to_string(),
            title: title.to_string(),
            description: format!("Learning goal: {:?}", detail),
            status: GoalStatus::Discovered,
            priority: 0.5,
            source: ObjectiveSource::LearningTarget,
            expected_value: 1.0,
            risk: 0.3,
            learning_value: 1.0,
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
