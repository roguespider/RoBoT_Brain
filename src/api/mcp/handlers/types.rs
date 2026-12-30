// src/api/mcp/handlers/types.rs
//! Shared handler contract types, split out of `handlers/mod.rs`
//! (LARGE_FILE_REFACTOR.md directory-module pattern): initialization and
//! execution errors, the `ToolHandler` trait, and the JSON-schema helper
//! every tools handler builds its `rmcp::model::Tool` definitions with.

/// Result of attempting to initialize a tool handler
pub type HandlerInitResult<T> = Result<T, HandlerInitError>;

/// Error during handler initialization
#[derive(Clone)]
pub struct HandlerInitError {
    pub category: String,
    pub message: String,
}

impl std::fmt::Debug for HandlerInitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HandlerInitError")
            .field("category", &self.category)
            .field("message", &self.message)
            .finish()
    }
}

impl HandlerInitError {
    pub fn new(category: &str, message: &str) -> Self {
        Self {
            category: category.to_string(),
            message: message.to_string(),
        }
    }
}

/// Error when executing a tool via MCP
#[derive(Clone)]
pub enum HandlerError {
    /// Tool was not found
    ToolNotFound(String),
    /// Tool execution failed
    ExecutionFailed(String),
    /// Invalid parameters
    InvalidParams(String),
}

impl std::fmt::Debug for HandlerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ToolNotFound(name) => f
                .debug_struct("HandlerError::ToolNotFound")
                .field("name", name)
                .finish(),
            Self::ExecutionFailed(msg) => f
                .debug_struct("HandlerError::ExecutionFailed")
                .field("msg", msg)
                .finish(),
            Self::InvalidParams(msg) => f
                .debug_struct("HandlerError::InvalidParams")
                .field("msg", msg)
                .finish(),
        }
    }
}

impl std::fmt::Display for HandlerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HandlerError::ToolNotFound(name) => write!(f, "Tool not found: {}", name),
            HandlerError::ExecutionFailed(msg) => write!(f, "Execution failed: {}", msg),
            HandlerError::InvalidParams(msg) => write!(f, "Invalid parameters: {}", msg),
        }
    }
}

impl std::error::Error for HandlerError {}

/// Trait for tool handlers - each handler manages a category of tools
///
/// This trait allows McpServerHandler to aggregate all tool handlers
/// while keeping them isolated. If one handler fails, others continue.
pub trait ToolHandler: Send + Sync {
    /// Get the category name for this handler
    fn category(&self) -> &str;

    /// Get the list of tool names this handler manages
    fn tool_names(&self) -> Vec<String>;

    /// Check if this handler is healthy (can process requests)
    fn is_healthy(&self) -> bool;

    /// Get all tools this handler manages as MCP Tool definitions
    ///
    /// Default implementation returns an empty vector.
    /// Override this method to provide actual tool definitions.
    fn get_tools(&self) -> Vec<rmcp::model::Tool> {
        Vec::new()
    }

    /// Execute a tool by name with arguments
    ///
    /// Each handler must implement this to handle its own tool execution.
    fn execute_tool(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> impl std::future::Future<
        Output = Result<crate::api::bridge::tools::ToolOutput, HandlerError>,
    > + Send;
}

/// Convert serde_json::Value to Arc<serde_json::Map<String, serde_json::Value>>
/// for use in Tool::new()
pub fn json_to_schema(
    schema: serde_json::Value,
) -> std::sync::Arc<serde_json::Map<String, serde_json::Value>> {
    match schema {
        serde_json::Value::Object(map) => std::sync::Arc::new(map),
        other => {
            let mut map = serde_json::Map::new();
            if let serde_json::Value::String(s) = other {
                map.insert("type".to_string(), serde_json::Value::String(s));
            }
            std::sync::Arc::new(map)
        }
    }
}
