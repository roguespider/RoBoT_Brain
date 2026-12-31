// src/planning/engine/planner/mod.rs
//! Core planning engine implementation
//!
//! Per Architecture §2.8:
//! Planning converts knowledge and goals into action.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use tokio::sync::RwLock;

use crate::experience::metrics::MetricsCollector;
use crate::planning::engine::types::{Plan, PlannerPolicy, PlannerStatistics};
use crate::planning::policy::PolicyEngine;
use crate::planning::reasoning::AutonomousReasoningEngine;
use crate::planning::state::{PlanCheckpoint, PlanningState};

/// Core planning engine
///
/// Per Architecture §2.8:
/// Planning converts knowledge and goals into action.
pub struct Planner {
    metrics: Arc<MetricsCollector>,
    active_plans: Arc<RwLock<HashMap<String, Plan>>>,
    policy: Arc<tokio::sync::RwLock<PlannerPolicy>>,
    policy_engine: Option<Arc<PolicyEngine>>,
    creativity_check: Option<Arc<dyn Fn(f32) -> bool + Send + Sync>>,
    stats: Arc<RwLock<PlannerStatistics>>,
    /// Autonomous reasoning engine (spec Reasoning Flow): the planner
    /// reasoning step. `create_plan` evaluates goals through it and `replan`
    /// adapts plans with its feedback.
    reasoning: Arc<std::sync::Mutex<AutonomousReasoningEngine>>,
    /// The spec PlanningState, continuously updated by the plan lifecycle
    /// and persisted when a database is wired.
    planning_state: Arc<RwLock<PlanningState>>,
    /// Database backing durable PlanningState persistence and checkpoint
    /// recovery. None = in-memory only (persistence is skipped honestly).
    database: Option<Arc<crate::database::sqlite::SqliteDatabase>>,
}

impl Planner {
    /// Create a new planner
    pub fn new(metrics: Arc<MetricsCollector>) -> Self {
        Self {
            metrics,
            active_plans: Arc::new(RwLock::new(HashMap::new())),
            policy: Arc::new(tokio::sync::RwLock::new(PlannerPolicy::default())),
            policy_engine: None,
            creativity_check: None,
            stats: Arc::new(RwLock::new(PlannerStatistics::default())),
            reasoning: Arc::new(std::sync::Mutex::new(AutonomousReasoningEngine::new())),
            planning_state: Arc::new(RwLock::new(PlanningState::default())),
            database: None,
        }
    }

    /// Attach the database backing durable PlanningState persistence and
    /// checkpoint recovery.
    ///
    /// Live caller: `setup_planner_workflow_acp` (MCP planner, called from
    /// App::new). The bootstrap PlanningInit step validates the resulting
    /// planner instead of re-wiring it.
    pub fn set_database(&mut self, database: Arc<crate::database::sqlite::SqliteDatabase>) {
        self.database = Some(database);
    }

    /// Restore the persisted PlanningState from the database (spec design
    /// principle: "Long-running objectives survive across sessions through
    /// persistent planning state"). Returns the number of restored plan
    /// checkpoints; 0 when no database is wired or nothing was persisted.
    ///
    /// Live caller: `setup_planner_workflow_acp` — at startup, before any
    /// plan tool runs. The bootstrap PlanningInit step validates the restored
    /// planner instead of restoring state a second time.
    pub async fn restore_persisted_state(&self) -> Result<usize> {
        let conn = match &self.database {
            Some(database) => database.connection()?,
            None => return Ok(0),
        };
        let restored = match crate::database::repositories::load_planning_state(&conn)? {
            Some(state) => state,
            None => return Ok(0),
        };
        let checkpoint_count = restored.checkpoints.len();
        let goal_count = restored.active_goals.len();
        {
            // Re-insert plan snapshots from checkpoints so long-running plans
            // survive restarts; live plans already in memory win.
            let mut plans = self.active_plans.write().await;
            for checkpoint in &restored.checkpoints {
                plans
                    .entry(checkpoint.plan.id.clone())
                    .or_insert_with(|| checkpoint.plan.clone());
            }
        }
        {
            let mut planning_state = self.planning_state.write().await;
            *planning_state = restored;
        }
        tracing::info!(
            checkpoints = checkpoint_count,
            goals = goal_count,
            "Planning state restored from persistence"
        );
        Ok(checkpoint_count)
    }

    /// Write the current PlanningState through to the database (no-op when no
    /// database is wired). Live callers: every plan lifecycle mutation via
    /// [`Planner::refresh_planning_state`].
    async fn persist_planning_state(&self) {
        let state = {
            let planning_state = self.planning_state.read().await;
            planning_state.clone()
        };
        if let Some(database) = &self.database {
            match database.connection() {
                Ok(conn) => {
                    if let Err(e) =
                        crate::database::repositories::upsert_planning_state(&conn, &state)
                    {
                        tracing::warn!("Planning state persistence failed: {e}");
                    }
                }
                Err(e) => {
                    tracing::warn!("Planning state database connection failed: {e}");
                }
            }
        }
    }

    /// Rebuild the derived PlanningState views from the live in-memory plans
    /// and persist. Live callers: every plan lifecycle mutation in this module
    /// tree (`create_plan`, `start_plan`, `complete_step`, `fail_step`,
    /// `cancel_plan`, `replan`, `seed`).
    async fn refresh_planning_state(&self) {
        let plans = {
            let plans = self.active_plans.read().await;
            plans.clone()
        };
        let mut planning_state = self.planning_state.write().await;
        planning_state.refresh_derived_views(&plans);
        drop(planning_state);
        self.persist_planning_state().await;
    }

    /// Save a durable checkpoint of a plan on the live execution path
    /// (`start_plan`). Checkpoints accumulate in
    /// [`PlanningState::checkpoints`] (bounded) and ride the persisted
    /// PlanningState snapshot; restore happens in
    /// [`Planner::restore_persisted_state`].
    ///
    /// Live caller: `Planner::start_plan` in
    /// `src/planning/engine/planner/lifecycle.rs`.
    async fn save_plan_checkpoint(&self, plan_id: &str) {
        const MAX_CHECKPOINTS: usize = 50;
        let checkpoint = {
            let plans = self.active_plans.read().await;
            plans.get(plan_id).map(|plan| PlanCheckpoint {
                plan_id: plan.id.clone(),
                plan: plan.clone(),
                step_index: plan
                    .steps
                    .iter()
                    .filter(|step| {
                        step.status == crate::planning::engine::types::StepStatus::Completed
                    })
                    .count(),
                timestamp: chrono::Utc::now().timestamp(),
            })
        };
        let Some(checkpoint) = checkpoint else {
            tracing::debug!(plan_id = %plan_id, "No plan to checkpoint (plan not found)");
            return;
        };
        {
            let mut planning_state = self.planning_state.write().await;
            planning_state.checkpoints.push(checkpoint);
            // Bound the checkpoint log so the persisted state cannot grow
            // without limit across sessions; oldest checkpoints are dropped.
            let excess = planning_state
                .checkpoints
                .len()
                .saturating_sub(MAX_CHECKPOINTS);
            if excess > 0 {
                planning_state.checkpoints.drain(..excess);
            }
        }
        self.persist_planning_state().await;
    }

    /// Set the creativity decision callback.
    /// This connects the planner to the personality system so that
    /// creative personality traits can influence replanning behavior.
    pub fn set_creativity_check(&mut self, check: impl Fn(f32) -> bool + Send + Sync + 'static) {
        self.creativity_check = Some(Arc::new(check));
    }

    /// Check if a creative approach should be used for replanning.
    /// Returns true when the personality system determines creativity is warranted
    /// given the problem complexity.
    fn should_use_creativity(&self, problem_complexity: f32) -> bool {
        self.creativity_check
            .as_ref()
            .map(|check| check(problem_complexity))
            .unwrap_or(false)
    }

    /// Update planning policy
    pub async fn update_policy(&self, policy: PlannerPolicy) {
        let mut current = self.policy.write().await;
        *current = policy;
    }

    /// Get current planning policy
    pub async fn get_policy(&self) -> PlannerPolicy {
        self.policy.read().await.clone()
    }

    /// Attach the policy engine for policy-based decision gating
    pub fn set_policy_engine(&mut self, engine: Arc<PolicyEngine>) {
        self.policy_engine = Some(engine);
    }
}

// --- Submodules ---

pub mod conversion;
pub mod decompose;
pub mod lifecycle;
pub mod maintenance;
pub mod replanning;
pub mod seed;
pub mod selection;
