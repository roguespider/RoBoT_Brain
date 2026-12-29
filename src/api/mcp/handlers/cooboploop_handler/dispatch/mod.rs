//! MCP tool dispatch for `CooboploopToolsHandler`.
//!
//! Extracted from `mod.rs` during the large-file split: this module owns the
//! `ToolHandler` implementation (tool listing, health check, and the
//! 44-arm dispatch match), while `mod.rs` keeps the handler struct and its
//! constructor. Child modules see the parent's private fields, so dispatch
//! reaches queue/registries/runner directly without visibility widening.
//!
//! Split further into domain submodules (LARGE_FILE_REFACTOR.md): the
//! `execute_tool` router keeps the exact tool-name set and forwards each name
//! to the submodule that owns its match arm, moved verbatim:
//! - `goals`: objective queue, goal evaluation, priority policy, capability
//!   registry, and autonomy-level tools
//! - `loop_control`: loop lifecycle, idle reevaluation, autonomous mode,
//!   interrupt, and post-task evaluation tools
//! - `strategic`: strategic objectives, mission, modification boundary, and
//!   strategic-status tools
//! - `opportunities`: opportunity intake, pending backlog, and review tools
//! - `research`: source discovery, research objectives, inspection, and
//!   hardware tools
//! - `human`: human-gated actions (approve, reject, provide knowledge)

mod goals;
mod human;
mod loop_control;
mod opportunities;
mod research;
mod strategic;

use super::CooboploopToolsHandler;
use crate::api::bridge::tools::ToolOutput;
use crate::api::mcp::handlers::{HandlerError, ToolHandler};

impl ToolHandler for CooboploopToolsHandler {
    fn category(&self) -> &str {
        "cooboploop"
    }

    fn tool_names(&self) -> Vec<String> {
        vec![
            "cooboploop_enqueue_goal".to_string(),
            "cooboploop_list_goals".to_string(),
            "cooboploop_get_goal".to_string(),
            "cooboploop_update_goal_status".to_string(),
            "cooboploop_delete_objective".to_string(),
            "cooboploop_run_source_discovery".to_string(),
            "cooboploop_evaluate_goal".to_string(),
            "cooboploop_reprioritize_queue".to_string(),
            "cooboploop_set_priority_policy".to_string(),
            "cooboploop_record_capability_outcome".to_string(),
            "cooboploop_get_capability_assessment".to_string(),
            "cooboploop_list_capabilities".to_string(),
            "cooboploop_start_loop".to_string(),
            "cooboploop_stop_loop".to_string(),
            "cooboploop_get_loop_status".to_string(),
            "cooboploop_run_single_cycle".to_string(),
            "cooboploop_step_loop".to_string(),
            "cooboploop_run_post_task_evaluation".to_string(),
            "cooboploop_get_idle_state".to_string(),
            "cooboploop_configure_idle_reevaluation_interval".to_string(),
            "cooboploop_create_research_objective".to_string(),
            "cooboploop_get_hardware_profile".to_string(),
            "cooboploop_detect_hardware_changes".to_string(),
            "cooboploop_run_inspection".to_string(),
            "cooboploop_get_modification_boundary".to_string(),
            "cooboploop_set_modification_boundary".to_string(),
            "cooboploop_run_opportunity_intake".to_string(),
            "cooboploop_get_pending_external_opportunities".to_string(),
            "cooboploop_set_autonomous_mode".to_string(),
            "cooboploop_get_autonomous_mode".to_string(),
            "cooboploop_list_strategic_objectives".to_string(),
            "cooboploop_add_strategic_objective".to_string(),
            "cooboploop_remove_strategic_objective".to_string(),
            "cooboploop_get_objective_hierarchy".to_string(),
            "cooboploop_set_mission".to_string(),
            "cooboploop_get_autonomy_levels".to_string(),
            "cooboploop_promote_autonomy".to_string(),
            "cooboploop_approve_action".to_string(),
            "cooboploop_reject_proposal".to_string(),
            "cooboploop_review_opportunity".to_string(),
            "cooboploop_modify_priority".to_string(),
            "cooboploop_interrupt_execution".to_string(),
            "cooboploop_set_strategic_status".to_string(),
            "cooboploop_provide_knowledge".to_string(),
        ]
    }

    fn is_healthy(&self) -> bool {
        let registry = match self.capability_registry.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let rust_autonomy =
            registry.get_autonomy(&crate::scheduler::cooboploop::capability::CapabilityId::Rust);
        self.runtime_adapters.is_complete()
            && crate::scheduler::cooboploop::capability::AutonomyLevel::ALL.len() == 4
            && crate::scheduler::cooboploop::capability::AutonomyLevel::ALL.contains(&rust_autonomy)
            && registry.autonomy_levels().len() >= registry.list().len()
    }

    fn get_tools(&self) -> Vec<rmcp::model::Tool> {
        use crate::api::bridge::tools::cooboploop::definitions;
        use crate::api::mcp::handlers::json_to_schema;
        definitions::all()
            .into_iter()
            .map(|t| rmcp::model::Tool::new(t.name, t.description, json_to_schema(t.input_schema)))
            .collect()
    }

    async fn execute_tool(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<ToolOutput, HandlerError> {
        match name {
            // Objective-queue / capability / autonomy tools (goals.rs)
            "cooboploop_enqueue_goal"
            | "cooboploop_list_goals"
            | "cooboploop_get_goal"
            | "cooboploop_update_goal_status"
            | "cooboploop_delete_objective"
            | "cooboploop_evaluate_goal"
            | "cooboploop_reprioritize_queue"
            | "cooboploop_set_priority_policy"
            | "cooboploop_record_capability_outcome"
            | "cooboploop_get_capability_assessment"
            | "cooboploop_list_capabilities"
            | "cooboploop_get_autonomy_levels"
            | "cooboploop_promote_autonomy"
            | "cooboploop_modify_priority" => self.execute_goal_tools(name, args).await,
            // Loop lifecycle tools (loop_control.rs)
            "cooboploop_start_loop"
            | "cooboploop_stop_loop"
            | "cooboploop_get_loop_status"
            | "cooboploop_run_single_cycle"
            | "cooboploop_step_loop"
            | "cooboploop_run_post_task_evaluation"
            | "cooboploop_get_idle_state"
            | "cooboploop_configure_idle_reevaluation_interval"
            | "cooboploop_set_autonomous_mode"
            | "cooboploop_get_autonomous_mode"
            | "cooboploop_interrupt_execution" => self.execute_loop_control_tools(name, args).await,
            // Strategic-objective / mission / boundary tools (strategic.rs)
            "cooboploop_get_modification_boundary"
            | "cooboploop_set_modification_boundary"
            | "cooboploop_list_strategic_objectives"
            | "cooboploop_add_strategic_objective"
            | "cooboploop_remove_strategic_objective"
            | "cooboploop_get_objective_hierarchy"
            | "cooboploop_set_mission"
            | "cooboploop_set_strategic_status" => self.execute_strategic_tools(name, args).await,
            // Opportunity tools (opportunities.rs)
            "cooboploop_run_opportunity_intake"
            | "cooboploop_get_pending_external_opportunities"
            | "cooboploop_review_opportunity" => self.execute_opportunity_tools(name, args).await,
            // Research / hardware tools (research.rs)
            "cooboploop_run_source_discovery"
            | "cooboploop_create_research_objective"
            | "cooboploop_get_hardware_profile"
            | "cooboploop_detect_hardware_changes"
            | "cooboploop_run_inspection" => self.execute_research_tools(name, args).await,
            // Human-gated actions (human.rs)
            "cooboploop_approve_action"
            | "cooboploop_reject_proposal"
            | "cooboploop_provide_knowledge" => self.execute_human_action_tools(name, args).await,
            _ => Err(HandlerError::ToolNotFound(name.to_string())),
        }
    }
}
