// src/tools/mod.rs
// MCP tools for Zed Editor integration

use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// Standard output type for MCP tool executions
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ToolOutput {
    /// Whether the tool execution was successful
    pub success: bool,
    /// The result data from the tool
    pub data: serde_json::Value,
    /// Optional error message if execution failed
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ToolOutput {
    /// Create a successful tool output
    pub fn success(data: serde_json::Value) -> Self {
        Self {
            success: true,
            data,
            error: None,
        }
    }

    /// Create a failed tool output
    pub fn error<E: std::fmt::Display>(msg: E) -> Self {
        Self {
            success: false,
            data: serde_json::json!({
                "error": msg.to_string(),
                "success": false,
            }),
            error: Some(msg.to_string()),
        }
    }
}

pub mod agent;
pub mod cooboploop;
pub mod developer_interface;
pub mod experience;
pub mod exploration;
pub mod hypothesis;
pub mod ingestor;
pub mod knowledge;
pub mod memory;
pub mod personality;
pub mod planner;
pub mod reflection;
pub mod search;
pub mod skills;
pub mod testing;
pub mod workflow;
pub mod world_model;

/// Global tool registry (lazily initialized, using Mutex since only written once at startup)
static TOOL_REGISTRY: std::sync::OnceLock<Arc<Mutex<ToolRegistry>>> = std::sync::OnceLock::new();

/// Tool registry for MCP tools
pub struct ToolRegistry {
    pub tools: Vec<crate::api::mcp::McpTool>,
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self { tools: Vec::new() }
    }
}

/// Capability level of a tool, per the Architecture's capability-negotiation
/// design (Tool Engine chapter; "Dynamic capability negotiation" is listed
/// under Future Evolution).
///
/// Ported from the retired duplicate tool-engine tree during duplicate-code
/// elimination: these negotiation semantics had no live equivalent, so the
/// logic is preserved here rather than dropped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CapabilityLevel {
    /// Basic functionality only.
    Basic,
    /// Extended functionality (e.g., read + read_range).
    Extended,
    /// Full functionality (e.g., read + read_range + stream + metadata).
    Full,
}

impl std::fmt::Display for CapabilityLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CapabilityLevel::Basic => write!(f, "basic"),
            CapabilityLevel::Extended => write!(f, "extended"),
            CapabilityLevel::Full => write!(f, "full"),
        }
    }
}

/// Negotiate a capability level between what a caller requests and what a tool
/// provider exposes. The negotiated level is the minimum of the two, with an
/// Extended or Full request requiring the provider to expose at least that
/// level; returns None when the provider cannot satisfy the request.
///
/// Semantics ported one-to-one from the retired duplicate tool-engine registry
/// (ToolContract::negotiate_capability) so the negotiation logic survives the
/// duplicate-code elimination.
pub fn negotiate_capability(
    requested: CapabilityLevel,
    available: CapabilityLevel,
) -> Option<CapabilityLevel> {
    match (requested, available) {
        (CapabilityLevel::Basic, _) => Some(CapabilityLevel::Basic),
        (CapabilityLevel::Extended, CapabilityLevel::Basic) => None,
        (CapabilityLevel::Extended, _) => Some(CapabilityLevel::Extended),
        (CapabilityLevel::Full, CapabilityLevel::Basic) => None,
        (CapabilityLevel::Full, CapabilityLevel::Extended) => None,
        (CapabilityLevel::Full, CapabilityLevel::Full) => Some(CapabilityLevel::Full),
    }
}

/// Register all MCP tools
pub fn register_tools() {
    // Get or create the registry
    let registry = TOOL_REGISTRY.get_or_init(|| Arc::new(Mutex::new(ToolRegistry::new())));

    // Register each tool category following the MCP Pipeline order:
    // ORDER MATTERS - tools are listed in the order they're meant to be used:
    // 1. Agent (ENTRY POINT - get_workflow, list_tools MUST be called first)
    // 2. Workflow (right after Agent since get_workflow is entry point)
    // 3. Memory (foundation - search_memory, store_memory, etc.)
    // 4. Experience (tracks all operations)
    // 5. Reflection (analyzes experience - get_patterns, get_insights)
    // 6. Search (uses memory, experience - global_search)
    // 7. Knowledge (stores learned info)
    // 8. Planner (planning operations)
    // 9. Exploration & Hypothesis (hypothesis generation & evaluation)
    // 10. Skills (uses planner, exploration)
    // 11. Ingestor (file ingestion)
    // 12. BackgroundWorkers (async workers)

    // Phase 1: ENTRY POINT - Agent tools (get_workflow, list_tools MUST be called first)
    let agent_tools = agent::definitions::all();
    tracing::info!("Registered {} agent tools", agent_tools.len());

    // Phase 2: Workflow Management (right after Agent since get_workflow is entry point)
    let workflow_tools = workflow::definitions::all();
    tracing::info!("Registered {} workflow tools", workflow_tools.len());

    // Phase 3: Memory Foundation
    let memory_tools = memory::definitions::all();
    tracing::info!("Registered {} memory tools", memory_tools.len());

    // Phase 4: Experience Tracking
    let experience_tools = experience::definitions::all();
    tracing::info!("Registered {} experience tools", experience_tools.len());

    // Phase 5: Reflection & Analysis
    let reflection_tools = reflection::definitions::all();
    tracing::info!("Registered {} reflection tools", reflection_tools.len());

    // Phase 6: Search
    let search_tools = search::tool_defs::all();
    tracing::info!("Registered {} search tools", search_tools.len());

    // Phase 7: Knowledge Base
    let knowledge_tools = knowledge::definitions::all();
    tracing::info!("Registered {} knowledge tools", knowledge_tools.len());

    // Phase 8: Planning
    let planner_tools = planner::definitions::all();
    tracing::info!("Registered {} planner tools", planner_tools.len());

    // Phase 9: Exploration & Learning
    let exploration_tools = exploration::definitions::all();
    tracing::info!("Registered {} exploration tools", exploration_tools.len());

    let hypothesis_tools = hypothesis::definitions::all();
    tracing::info!("Registered {} hypothesis tools", hypothesis_tools.len());

    // Phase 10: Skills
    let skills_tools = skills::definitions::all();
    tracing::info!("Registered {} skills tools", skills_tools.len());

    // Phase 11: File Operations
    let ingestor_tools = ingestor::definitions::all();
    tracing::info!("Registered {} ingestor tools", ingestor_tools.len());

    // Phase 12: Developer Interface
    let developer_interface_tools = developer_interface::definitions::all();
    tracing::info!(
        "Registered {} developer interface tools",
        developer_interface_tools.len()
    );

    // Phase 13: Testing & Validation (Architecture Chapter 30)
    let testing_tools = testing::definitions::all();
    tracing::info!("Registered {} testing tools", testing_tools.len());

    // Collect all tools in pipeline order (Agent entry point first)
    let all_tools = agent_tools
        .into_iter()
        .chain(workflow_tools)
        .chain(memory_tools)
        .chain(experience_tools)
        .chain(reflection_tools)
        .chain(search_tools)
        .chain(knowledge_tools)
        .chain(planner_tools)
        .chain(exploration_tools)
        .chain(hypothesis_tools)
        .chain(skills_tools)
        .chain(ingestor_tools)
        .chain(cooboploop::definitions::all())
        .chain(testing_tools)
        .chain(developer_interface_tools)
        .collect();

    // Update registry using mutex lock with error handling
    match registry.lock() {
        Ok(mut reg) => {
            reg.tools = all_tools;
            tracing::info!("Total MCP tools registered: {}", reg.tools.len());
        }
        Err(poisoned) => {
            // Handle poisoned mutex gracefully
            let mut reg = poisoned.into_inner();
            reg.tools = all_tools;
            tracing::info!(
                "Total MCP tools registered (recovered from poison): {}",
                reg.tools.len()
            );
        }
    }
}

/// Return a point-in-time copy of all registered tools.
pub fn registered_tools_snapshot() -> Vec<crate::api::mcp::McpTool> {
    match TOOL_REGISTRY.get() {
        Some(registry) => match registry.lock() {
            Ok(registered) => registered.tools.clone(),
            Err(poisoned) => poisoned.into_inner().tools.clone(),
        },
        None => Vec::new(),
    }
}

/// Get all registered tools.
pub async fn get_tools_async() -> Vec<crate::api::mcp::McpTool> {
    use crate::scheduler::cooboploop::llm_provider::ToolRegistry as ReplaceableToolRegistry;

    let registry = crate::scheduler::cooboploop::llm_provider::DefaultToolRegistry;
    ReplaceableToolRegistry::list_tools(&registry)
}
