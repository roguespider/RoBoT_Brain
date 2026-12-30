// src/api/mcp/handlers/mod.rs
// MCP tool handlers - HOW tools respond to MCP protocol
//
// Architecture:
// - This module contains ONLY MCP protocol handlers
// - Each handler implements ToolHandler trait for its local type
// - McpServerHandler aggregates all handlers via the ToolHandler trait
// - Graceful degradation: if a handler fails to init, log warning but continue
//
// Separation of concerns:
// - tools/ contains WHAT tools exist (definitions, schemas)
// - mcp/handlers/ contains HOW tools respond to MCP (execution logic)
//
// Split into focused submodules by responsibility (LARGE_FILE_REFACTOR.md),
// following the `loop_runner/` directory-module convention:
// - `types`: shared handler contract types (HandlerInitError, HandlerError,
//   HandlerInitResult, ToolHandler trait, json_to_schema)
// - `collection`: ToolHandlerCollection registration and read surface
//   (initialize_all, count_tools, is_healthy, get_all_tools, get_tool)
// - `dispatch`: the call_tool dispatch choke point (cognitive-trace emission +
//   security gate), dispatch_tool routing, record_tool_trace
//
// All previously public paths are re-exported here so existing imports of
// `crate::api::mcp::handlers::*` keep working unchanged.

pub mod acp_handler;
pub mod agent_handler;
pub mod collection;
pub mod conversation_handler;
pub mod cooboploop_handler;
pub mod developer_interface_handler;
pub mod dispatch;
pub mod experience_handler;
pub mod exploration_handler;
pub mod hypothesis_handler;
pub mod ingestor_handler;
pub mod knowledge_handler;
pub mod memory_handler;
pub mod personality_handler;
pub mod planner_handler;
pub mod reflection_handler;
pub mod search_handler;
pub mod skills_handler;
pub mod testing_handler;
pub mod types;
pub mod workflow_handler;
pub mod world_model_handler;

pub use collection::ToolHandlerCollection;
pub use types::{HandlerError, HandlerInitError, HandlerInitResult, ToolHandler, json_to_schema};

pub use acp_handler::AcpToolsHandler;
pub use agent_handler::AgentToolsHandler;
pub use conversation_handler::ConversationToolsHandler;
pub use cooboploop_handler::CooboploopToolsHandler;
pub use developer_interface_handler::DeveloperInterfaceToolsHandler;
pub use experience_handler::ExperienceToolsHandler;
pub use exploration_handler::ExplorationToolsHandler;
pub use hypothesis_handler::HypothesisToolsHandler;
pub use ingestor_handler::IngestorToolsHandler;
pub use knowledge_handler::KnowledgeToolsHandler;
pub use memory_handler::MemoryToolsHandler;
pub use personality_handler::PersonalityToolsHandler;
pub use planner_handler::PlannerToolsHandler;
pub use reflection_handler::ReflectionToolsHandler;
pub use search_handler::SearchToolsHandler;
pub use skills_handler::SkillsToolsHandler;
pub use testing_handler::TestingToolsHandler;
pub use workflow_handler::WorkflowToolsHandler;
pub use world_model_handler::WorldModelToolsHandler;
