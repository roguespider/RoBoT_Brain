// src/api/mcp/handlers/collection.rs
//! Tool handler collection, split out of `handlers/mod.rs`
//! (LARGE_FILE_REFACTOR.md directory-module pattern): the aggregate struct,
//! graceful-degradation registration of every handler, and the collection
//! read surface (counts, health, tool listing, tool lookup).

use std::sync::Arc;

use super::{
    AcpToolsHandler, AgentToolsHandler, ConversationToolsHandler, CooboploopToolsHandler,
    DeveloperInterfaceToolsHandler, ExperienceToolsHandler, ExplorationToolsHandler,
    HypothesisToolsHandler, IngestorToolsHandler, KnowledgeToolsHandler, MemoryToolsHandler,
    PersonalityToolsHandler, PlannerToolsHandler, ReflectionToolsHandler, SearchToolsHandler,
    SkillsToolsHandler, TestingToolsHandler, WorkflowToolsHandler, WorldModelToolsHandler,
    types::{HandlerInitError, ToolHandler},
};

/// Macro to initialize a single tool handler with graceful degradation.
/// Attempts to create the handler, logs success with tool count,
/// or logs warning and captures the error.
macro_rules! init_handler {
    ($field:ident, $HandlerType:ty, $context:expr, $collection:expr, $errors:expr, $name:expr) => {
        match <$HandlerType>::new($context.clone()) {
            Ok(handler) => {
                tracing::info!(
                    "{} tools handler initialized with {} tools",
                    $name,
                    handler.tool_names().len()
                );
                $collection.$field = Some(handler);
            }
            Err(e) => {
                tracing::warn!(
                    "Failed to initialize {} tools handler: {}",
                    $name,
                    e.message
                );
                $errors.push(e);
            }
        }
    };
}

/// Collection of all tool handlers with graceful degradation
#[derive(Clone, Default)]
pub struct ToolHandlerCollection {
    pub cooboploop: Option<CooboploopToolsHandler>,
    pub acp: Option<AcpToolsHandler>,
    pub agent: Option<AgentToolsHandler>,
    pub experience: Option<ExperienceToolsHandler>,
    pub exploration: Option<ExplorationToolsHandler>,
    pub hypothesis: Option<HypothesisToolsHandler>,
    pub ingestor: Option<IngestorToolsHandler>,
    pub knowledge: Option<KnowledgeToolsHandler>,
    pub memory: Option<MemoryToolsHandler>,
    pub personality: Option<PersonalityToolsHandler>,
    pub planner: Option<PlannerToolsHandler>,
    pub reflection: Option<ReflectionToolsHandler>,
    pub search: Option<SearchToolsHandler>,
    pub skills: Option<SkillsToolsHandler>,
    pub workflow: Option<WorkflowToolsHandler>,
    pub world_model: Option<WorldModelToolsHandler>,
    pub conversation: Option<ConversationToolsHandler>,
    pub developer_interface: Option<DeveloperInterfaceToolsHandler>,
    pub testing: Option<TestingToolsHandler>,
}

impl ToolHandlerCollection {
    /// Create a new empty collection
    pub fn new() -> Self {
        Self::default()
    }

    /// Initialize all handlers with graceful degradation
    ///
    /// Returns a vector of any errors encountered during initialization.
    /// Handlers that fail to initialize are set to None and the system continues.
    pub fn initialize_all(
        context: Arc<crate::api::mcp::McpContext>,
    ) -> (Self, Vec<HandlerInitError>) {
        let mut collection = Self::new();
        let mut errors = Vec::new();

        // Initialize each handler, capturing errors but continuing
        init_handler!(acp, AcpToolsHandler, context, collection, errors, "ACP");
        init_handler!(
            cooboploop,
            CooboploopToolsHandler,
            context,
            collection,
            errors,
            "Cooboploop"
        );
        init_handler!(
            agent,
            AgentToolsHandler,
            context,
            collection,
            errors,
            "Agent"
        );
        init_handler!(
            experience,
            ExperienceToolsHandler,
            context,
            collection,
            errors,
            "Experience"
        );
        init_handler!(
            exploration,
            ExplorationToolsHandler,
            context,
            collection,
            errors,
            "Exploration"
        );
        init_handler!(
            hypothesis,
            HypothesisToolsHandler,
            context,
            collection,
            errors,
            "Hypothesis"
        );
        init_handler!(
            ingestor,
            IngestorToolsHandler,
            context,
            collection,
            errors,
            "Ingestor"
        );
        init_handler!(
            knowledge,
            KnowledgeToolsHandler,
            context,
            collection,
            errors,
            "Knowledge"
        );
        init_handler!(
            memory,
            MemoryToolsHandler,
            context,
            collection,
            errors,
            "Memory"
        );
        init_handler!(
            personality,
            PersonalityToolsHandler,
            context,
            collection,
            errors,
            "Personality"
        );
        init_handler!(
            planner,
            PlannerToolsHandler,
            context,
            collection,
            errors,
            "Planner"
        );
        init_handler!(
            reflection,
            ReflectionToolsHandler,
            context,
            collection,
            errors,
            "Reflection"
        );
        init_handler!(
            search,
            SearchToolsHandler,
            context,
            collection,
            errors,
            "Search"
        );
        init_handler!(
            skills,
            SkillsToolsHandler,
            context,
            collection,
            errors,
            "Skills"
        );
        init_handler!(
            workflow,
            WorkflowToolsHandler,
            context,
            collection,
            errors,
            "Workflow"
        );
        init_handler!(
            world_model,
            WorldModelToolsHandler,
            context,
            collection,
            errors,
            "World-model"
        );
        init_handler!(
            conversation,
            ConversationToolsHandler,
            context,
            collection,
            errors,
            "Conversation"
        );
        init_handler!(
            developer_interface,
            DeveloperInterfaceToolsHandler,
            context,
            collection,
            errors,
            "Developer interface"
        );
        init_handler!(
            testing,
            TestingToolsHandler,
            context,
            collection,
            errors,
            "Testing"
        );

        let total_tools = collection.count_tools();
        tracing::info!(
            "Tool handlers initialization complete: {} total tools loaded, {} errors",
            total_tools,
            errors.len()
        );

        (collection, errors)
    }

    /// Count total number of tools across all handlers
    pub fn count_tools(&self) -> usize {
        let mut count = 0;
        if let Some(ref h) = self.acp {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.cooboploop {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.agent {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.experience {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.exploration {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.hypothesis {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.ingestor {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.knowledge {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.memory {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.personality {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.planner {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.reflection {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.search {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.skills {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.workflow {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.world_model {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.conversation {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.developer_interface {
            count += h.tool_names().len();
        }
        if let Some(ref h) = self.testing {
            count += h.tool_names().len();
        }
        count
    }

    /// Check overall health of all handlers
    pub fn is_healthy(&self) -> bool {
        // At least one handler should be healthy
        self.acp.as_ref().is_some_and(|h| h.is_healthy())
            || self.cooboploop.as_ref().is_some_and(|h| h.is_healthy())
            || self.agent.as_ref().is_some_and(|h| h.is_healthy())
            || self.experience.as_ref().is_some_and(|h| h.is_healthy())
            || self.exploration.as_ref().is_some_and(|h| h.is_healthy())
            || self.hypothesis.as_ref().is_some_and(|h| h.is_healthy())
            || self.ingestor.as_ref().is_some_and(|h| h.is_healthy())
            || self.knowledge.as_ref().is_some_and(|h| h.is_healthy())
            || self.memory.as_ref().is_some_and(|h| h.is_healthy())
            || self.personality.as_ref().is_some_and(|h| h.is_healthy())
            || self.planner.as_ref().is_some_and(|h| h.is_healthy())
            || self.reflection.as_ref().is_some_and(|h| h.is_healthy())
            || self.search.as_ref().is_some_and(|h| h.is_healthy())
            || self.skills.as_ref().is_some_and(|h| h.is_healthy())
            || self.workflow.as_ref().is_some_and(|h| h.is_healthy())
            || self.world_model.as_ref().is_some_and(|h| h.is_healthy())
            || self.conversation.as_ref().is_some_and(|h| h.is_healthy())
            || self
                .developer_interface
                .as_ref()
                .is_some_and(|h| h.is_healthy())
            || self.testing.as_ref().is_some_and(|h| h.is_healthy())
    }

    /// Get all tools from all handlers as MCP Tool definitions
    pub fn get_all_tools(&self) -> Vec<rmcp::model::Tool> {
        let mut tools = Vec::new();
        if let Some(ref h) = self.acp {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.cooboploop {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.agent {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.experience {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.exploration {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.hypothesis {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.ingestor {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.knowledge {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.memory {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.personality {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.planner {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.reflection {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.search {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.skills {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.workflow {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.world_model {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.conversation {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.developer_interface {
            tools.extend(h.get_tools());
        }
        if let Some(ref h) = self.testing {
            tools.extend(h.get_tools());
        }
        tools
    }

    /// Get a single tool by name from any handler
    pub fn get_tool(&self, name: &str) -> Option<rmcp::model::Tool> {
        if let Some(tool) = self
            .acp
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .cooboploop
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .agent
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .experience
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .exploration
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .hypothesis
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .ingestor
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .knowledge
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .memory
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .personality
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .planner
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .reflection
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .search
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .skills
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .workflow
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .world_model
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .conversation
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .developer_interface
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        if let Some(tool) = self
            .testing
            .as_ref()
            .and_then(|h| h.get_tools().into_iter().find(|t| t.name == name))
        {
            return Some(tool);
        }
        None
    }
}
