// src/bridge/app/initialization/workflow_acp.rs
//! Wire planner, create workflow engine, and set up ACP router/registry.

use std::sync::Arc;

use crate::api::acp::{AcpRegistry, AcpRouter};
use crate::execution::workflows::engine::WorkflowEngine;
use crate::experience::coordinator::ExperienceCoordinator;
use crate::experience::metrics::MetricsCollector;
use crate::memory::retrieval::MemoryRetrieval;
use crate::planning::{Planner, PolicyEngine};

/// Build the planner, workflow engine, and ACP router/registry.
///
/// Wires personality creativity and policy engine into the planner,
/// creates the workflow engine, then creates and configures the ACP
/// router/registry with handlers and system agents.
pub async fn setup_planner_workflow_acp(
    metrics: &Arc<MetricsCollector>,
    database: &Arc<crate::database::sqlite::SqliteDatabase>,
    coordinator: &Arc<ExperienceCoordinator>,
    policy_engine: &Arc<PolicyEngine>,
    shared_personality: &Arc<std::sync::Mutex<crate::common::personality::Personality>>,
    memory_retrieval: Option<Arc<MemoryRetrieval>>,
    approval_queue: crate::execution::approval::ApprovalQueue,
) -> (
    Arc<Planner>,
    Arc<WorkflowEngine>,
    Arc<AcpRouter>,
    Arc<AcpRegistry>,
) {
    // Create planning system
    let mut planner = Planner::new(metrics.clone());

    // Wire durable PlanningState persistence and restore any persisted state
    // (spec design principle: long-running objectives survive across sessions
    // through persistent planning state).
    planner.set_database(database.clone());
    match planner.restore_persisted_state().await {
        Ok(checkpoint_count) => {
            tracing::info!(
                checkpoints = checkpoint_count,
                "Planning state restored from persistence"
            );
        }
        Err(e) => {
            tracing::warn!("Planning state restore failed: {e}");
        }
    }

    // Wire personality creativity into planner for decision-making
    let shared_personality_clone = shared_personality.clone();
    planner.set_creativity_check(
        move |complexity: f32| match shared_personality_clone.lock() {
            Ok(guard) => guard.should_use_creativity(complexity),
            Err(poisoned) => {
                tracing::error!("Personality mutex poisoned in creativity check");
                poisoned.into_inner().should_use_creativity(complexity)
            }
        },
    );

    // Wire policy engine into planner for policy-based action gating
    planner.set_policy_engine(policy_engine.clone());

    // Seed with default maintenance plan so the plans engine is not empty
    if let Err(e) = planner.seed().await {
        tracing::warn!("Planner seed failed: {e}");
    }

    let planner = Arc::new(planner);

    // Create workflow engine with database access, coordinator for event integration,
    // and memory retrieval for automatic context enrichment
    let mut workflow_engine = WorkflowEngine::with_database_and_coordinator(
        metrics.clone(),
        database.clone(),
        coordinator.clone(),
        memory_retrieval,
    );
    // Human approval gate (Architecture Chapter 12): the engine produces
    // approval requests for sensitive step actions; the human action path
    // consumes them through the same shared queue instance.
    workflow_engine.set_approval_queue(approval_queue);
    let workflow_engine = Arc::new(workflow_engine);
    tracing::info!("Workflow engine initialized with coordinator and memory retrieval");

    // Create ACP router and registry. The router persists every routed
    // message to the `routed_events` table (spec Chapter 4 audit trail).
    let acp_registry = Arc::new(AcpRegistry::new());
    let acp_router = Arc::new(AcpRouter::new(acp_registry.clone()).with_database(database.clone()));

    // Register a default Inform broadcast handler so broadcast-style ACP
    // messages are observed even when no agent-specific handler exists.
    acp_router
        .register_handler(crate::api::acp::message::AcpMessageType::Inform, |msg| {
            tracing::info!(
                "ACP Inform broadcast received from {}: {}",
                msg.sender,
                msg.payload,
            );
            Ok(None)
        })
        .map_err(|e| anyhow::anyhow!("Failed to register ACP Inform handler: {}", e))
        .ok();

    // Register system agents
    let system_agent = crate::api::acp::system_agent::create_system_agent();
    let worker_agent = crate::api::acp::system_agent::create_worker_agent();
    if let Err(e) = acp_registry.register(system_agent) {
        tracing::debug!("Failed to register system agent: {e}");
    }
    if let Err(e) = acp_registry.register(worker_agent) {
        tracing::debug!("Failed to register worker agent: {e}");
    }
    tracing::info!("ACP system agents registered (system:main, worker:1)");

    (planner, workflow_engine, acp_router, acp_registry)
}
