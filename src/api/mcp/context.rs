// src/bridge/mcp/context.rs

// MCP context for sharing state across handlers

use std::sync::{Arc, Mutex};

use crate::api::acp::{AcpRegistry, AcpRouter};
use crate::api::bridge::app::agent::SafetyGate;
use crate::common::personality::Personality;
use crate::conversation::ConversationEngine;
use crate::database::sqlite::SqliteDatabase;
use crate::execution::skills::{SkillExecutor, SkillRegistry};
use crate::execution::workflows::enforcement::WorkflowEnforcer;
use crate::execution::workflows::engine::WorkflowEngine;
use crate::experience::bus::ExperienceBus;
use crate::experience::coordinator::ExperienceCoordinator;
use crate::experience::evolution::EvolutionEngine;
use crate::experience::hypothesis::HypothesisEngine;
use crate::experience::metrics::Metrics;
use crate::experience::queue::JobQueue;
use crate::experience::reflection::ReflectionEngine;
use crate::experience::scheduler::Scheduler;
use crate::experience::worker_manager::WorkerManager;
use crate::knowledge::KnowledgeStore;
use crate::memory::{MemoryRetrieval, PermanentMemory, WorkingMemory};
use crate::planning::{Planner, PolicyEngine};
use crate::storage::StorageArchitecture;

use super::types::{McpCapabilities, McpServerInfo};

/// McpBridge context shared across handlers
pub struct McpContext {
    /// Database layer
    pub database: Arc<SqliteDatabase>,

    /// Durable job queue for experience processing
    pub job_queue: Arc<Mutex<JobQueue>>,

    /// Event bus
    pub bus: Arc<ExperienceBus>,

    /// Experience coordinator (used by experience tools)
    pub coordinator: Arc<ExperienceCoordinator>,

    /// Background worker manager (per Architecture §22)
    pub worker_manager: Arc<WorkerManager>,

    /// Reflection engine (used by reflection tools)
    pub reflection: Arc<ReflectionEngine>,
    /// Hypothesis engine sharing the app-wide hypothesis graph
    /// (wired into the CoObOpLoop research cascade, research_engine.md §2).
    pub hypothesis_engine: Arc<HypothesisEngine>,

    /// Evolution engine
    pub evolution: Arc<EvolutionEngine>,

    /// Background scheduler
    pub scheduler: Arc<Scheduler>,

    /// Metrics collector
    pub metrics: Arc<Metrics>,

    /// Knowledge system - manages validated knowledge (used by knowledge tools)
    pub knowledge: Arc<KnowledgeStore>,

    /// Planner - task decomposition and execution (used by planner tools)
    pub planner: Arc<Planner>,

    /// Policy engine - decision-making rules
    pub policy: Arc<PolicyEngine>,

    /// Working memory - short-term memory layer
    pub working_memory: Arc<WorkingMemory>,

    /// Permanent memory - long-term memory layer
    pub permanent_memory: Arc<PermanentMemory>,

    /// Memory retrieval - unified retrieval across layers
    pub memory_retrieval: Arc<MemoryRetrieval>,

    /// Workflow engine - structured workflow execution
    pub workflow_engine: Arc<WorkflowEngine>,

    /// Skill registry - manages reusable capabilities (per Architecture §15)
    pub skills: Arc<SkillRegistry>,

    /// Skill executor - executes skills and tracks execution metrics
    /// (per Architecture §15 "Skill::track_execution_metrics()")
    pub skill_executor: Arc<SkillExecutor>,

    /// ACP router for inter-agent communication
    pub acp_router: Arc<AcpRouter>,

    /// ACP registry for agent registration
    pub acp_registry: Arc<AcpRegistry>,

    /// Memory event bus - per Architecture §35 (short-term: in-memory event bus)

    /// Personality — shared behavioral model (Architecture §13). Provides
    /// emotional weighting for the agent loop and other subsystems.
    pub personality: Arc<Mutex<Personality>>,

    /// Safety gate for the agent loop (Architecture §16, TASK-V2-07).
    pub safety_gate: Arc<SafetyGate>,

    /// World Model — typed entity-relationship graph (Architecture §14,
    /// TASK-V2-06). Stores understanding of how the world works.
    pub world_model: Arc<crate::knowledge::world_model::WorldModel>,

    /// Workflow enforcement engine (Architecture §22 workflow gate).
    pub enforcer: Arc<WorkflowEnforcer>,

    /// Shared human approval queue (Architecture Chapter 12 "Human Approval"):
    /// the workflow engine gates sensitive step actions on it (producer);
    /// the human action path resolves its requests (consumer).
    pub approval_queue: crate::execution::approval::ApprovalQueue,

    /// Conversation Engine (Architecture Chapter 6).
    pub conversation_engine: Arc<std::sync::Mutex<ConversationEngine>>,

    /// Storage Architecture: storage layers, policies, audit trails (Architecture Chapter 21).
    pub storage: std::sync::Mutex<StorageArchitecture>,

    /// Server info
    pub server_info: McpServerInfo,

    /// Server capabilities
    pub capabilities: McpCapabilities,
}

impl McpContext {
    pub fn new(
        systems: crate::api::bridge::app::initialization::mcp_context::McpContextSystems,
    ) -> Self {
        let crate::api::bridge::app::initialization::mcp_context::McpContextSystems {
            database,
            job_queue,
            bus,
            coordinator,
            worker_manager,
            reflection_engine: reflection,
            hypothesis_engine,
            evolution_engine: evolution,
            scheduler,
            metrics,
            knowledge_store: knowledge,
            planner,
            policy_engine: policy,
            working_memory_core: working_memory,
            permanent_memory,
            memory_retrieval,
            workflow_engine,
            skills_registry: skills,
            acp_router,
            acp_registry,
            shared_personality: personality,
            world_model,
            enforcer,
            approval_queue,
            conversation_engine,
            storage,
        } = systems;
        let skill_executor = Arc::new(SkillExecutor::with_subsystems(
            skills.clone(),
            crate::execution::skills::executor::SubsystemRefs {
                permanent_memory: permanent_memory.clone(),
                working_memory: working_memory.clone(),
                memory_retrieval: memory_retrieval.clone(),
                planner: planner.clone(),
                database: database.clone(),
                experience: coordinator.clone(),
            },
        ));
        let safety_gate = Arc::new(SafetyGate::new());
        Self {
            database,
            job_queue,
            bus,
            coordinator,
            worker_manager,
            reflection,
            hypothesis_engine,
            evolution,
            scheduler,
            metrics,
            knowledge,
            planner,
            policy,
            working_memory,
            permanent_memory,
            memory_retrieval,
            workflow_engine,
            skills,
            skill_executor,
            acp_router,
            acp_registry,
            personality,
            safety_gate,
            world_model,
            enforcer,
            approval_queue,
            conversation_engine,
            storage: std::sync::Mutex::new(storage),
            server_info: McpServerInfo::from_name_version(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
            ),
            capabilities: McpCapabilities::all(),
        }
    }
}
