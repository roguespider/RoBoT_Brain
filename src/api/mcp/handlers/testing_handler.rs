// src/api/mcp/handlers/testing_handler.rs
// Testing & Validation tools handler - handles Chapter 30 validation MCP tools.
//
// Dispatches to the real execution logic in
// `crate::api::bridge::tools::testing::execute`, which drives the
// `crate::testing` subsystem against the live database.

use crate::api::bridge::tools::testing;
use crate::api::mcp::McpContext;
use crate::api::mcp::handlers::{HandlerError, HandlerInitError, HandlerInitResult, ToolHandler};
use std::sync::Arc;

/// Handler for Testing & Validation tools (Architecture Chapter 30).
#[derive(Clone)]
pub struct TestingToolsHandler {
    context: Arc<McpContext>,
}

impl TestingToolsHandler {
    /// Create a new testing tools handler.
    pub fn new(context: Arc<McpContext>) -> HandlerInitResult<Self> {
        // Validate that required dependencies exist
        if context.database.connection().is_err() {
            return Err(HandlerInitError::new(
                "testing",
                "Database connection not available",
            ));
        }

        Ok(Self { context })
    }
}

impl ToolHandler for TestingToolsHandler {
    fn category(&self) -> &str {
        "testing"
    }

    fn tool_names(&self) -> Vec<String> {
        vec![
            testing::definitions::RUN_VALIDATION_SUITE.to_string(),
            testing::definitions::RUN_BENCHMARKS.to_string(),
            testing::definitions::RUN_PERFORMANCE.to_string(),
            testing::definitions::GET_TEST_HISTORY.to_string(),
            testing::definitions::GET_BENCHMARK_HISTORY.to_string(),
            testing::definitions::LIST_FAILURES.to_string(),
            testing::definitions::RUN_REGRESSION_CHECK.to_string(),
            testing::definitions::RUN_REPLAY.to_string(),
            testing::definitions::RUN_ARCHITECTURE_VALIDATION.to_string(),
        ]
    }

    fn is_healthy(&self) -> bool {
        self.context.database.connection().is_ok()
    }

    fn get_tools(&self) -> Vec<rmcp::model::Tool> {
        use crate::api::mcp::handlers::json_to_schema;
        vec![
            rmcp::model::Tool::new(
                testing::definitions::RUN_VALIDATION_SUITE,
                "Run a Chapter 30 validation suite: cognitive, failure, security, continuous, architecture, or all.",
                json_to_schema(serde_json::json!({
                    "type": "object",
                    "properties": {
                        "suite": {
                            "type": "string",
                            "description": "Validation suite to run",
                            "enum": ["cognitive", "failure", "security", "continuous", "architecture", "all"]
                        }
                    },
                    "required": ["suite"]
                })),
            ).with_title("Testing Run Validation Suite"),
            rmcp::model::Tool::new(
                testing::definitions::RUN_BENCHMARKS,
                "Run Chapter 30 benchmarks against the live database: memory, reasoning, tool, learning, or all.",
                json_to_schema(serde_json::json!({
                    "type": "object",
                    "properties": {
                        "category": {
                            "type": "string",
                            "description": "Benchmark category to run",
                            "enum": ["memory", "reasoning", "tool", "learning", "all"]
                        }
                    },
                    "required": ["category"]
                })),
            ).with_title("Testing Run Benchmarks"),
            rmcp::model::Tool::new(
                testing::definitions::RUN_PERFORMANCE,
                "Run Chapter 30 performance measurements: latency, throughput, database, or all.",
                json_to_schema(serde_json::json!({
                    "type": "object",
                    "properties": {
                        "operation": {
                            "type": "string",
                            "description": "Performance operation to measure",
                            "enum": ["latency", "throughput", "database", "all"]
                        }
                    },
                    "required": ["operation"]
                })),
            ).with_title("Testing Run Performance"),
            rmcp::model::Tool::new(
                testing::definitions::GET_TEST_HISTORY,
                "List recent recorded test runs from the test_runs table.",
                json_to_schema(serde_json::json!({
                    "type": "object",
                    "properties": {
                        "limit": {
                            "type": "number",
                            "description": "Maximum number of runs to return (default 20, max 200)",
                            "default": 20
                        }
                    }
                })),
            ).with_title("Testing Get Test History"),
            rmcp::model::Tool::new(
                testing::definitions::GET_BENCHMARK_HISTORY,
                "List recorded benchmark measurements for a category and metric.",
                json_to_schema(serde_json::json!({
                    "type": "object",
                    "properties": {
                        "category": {
                            "type": "string",
                            "description": "Benchmark category (memory, reasoning, tool, learning)"
                        },
                        "metric": {
                            "type": "string",
                            "description": "Metric name (e.g. search_latency_ms)"
                        },
                        "limit": {
                            "type": "number",
                            "description": "Maximum number of records to return (default 20, max 200)",
                            "default": 20
                        }
                    },
                    "required": ["category", "metric"]
                })),
            ).with_title("Testing Get Benchmark History"),
            rmcp::model::Tool::new(
                testing::definitions::LIST_FAILURES,
                "List recorded failures, optionally only unresolved ones.",
                json_to_schema(serde_json::json!({
                    "type": "object",
                    "properties": {
                        "limit": {
                            "type": "number",
                            "description": "Maximum number of failures to return (default 20, max 200)",
                            "default": 20
                        },
                        "unresolved_only": {
                            "type": "boolean",
                            "description": "Only return unresolved failures (default false)",
                            "default": false
                        }
                    }
                })),
            ).with_title("Testing List Failures"),
            rmcp::model::Tool::new(
                testing::definitions::RUN_REGRESSION_CHECK,
                "Detect regressions between a current test run and a baseline run (or the latest earlier run of the same suite).",
                json_to_schema(serde_json::json!({
                    "type": "object",
                    "properties": {
                        "current_run_id": {
                            "type": "string",
                            "description": "Test run id to compare (must exist in test_runs)"
                        },
                        "baseline_run_id": {
                            "type": "string",
                            "description": "Optional baseline run id; when absent, the latest earlier run of the same suite is used"
                        }
                    },
                    "required": ["current_run_id"]
                })),
            ).with_title("Testing Run Regression Check"),
            rmcp::model::Tool::new(
                testing::definitions::RUN_REPLAY,
                "Record a cognitive trace and replay it deterministically on fresh temporary databases.",
                json_to_schema(serde_json::json!({
                    "type": "object",
                    "properties": {
                        "trace_id": {
                            "type": "string",
                            "description": "Unique id for the trace"
                        },
                        "steps": {
                            "type": "array",
                            "description": "Ordered trace steps; each step is an object with 'op' (store_memory, store_experience, record_knowledge) and the fields of the matching TraceStep variant",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "op": {
                                        "type": "string",
                                        "enum": ["store_memory", "store_experience", "record_knowledge"]
                                    },
                                    "id": { "type": "string" },
                                    "content": { "type": "string" },
                                    "goal": { "type": "string" },
                                    "result": { "type": "string" },
                                    "statement": { "type": "string" }
                                },
                                "required": ["op", "id"]
                            }
                        }
                    },
                    "required": ["trace_id", "steps"]
                })),
            ).with_title("Testing Run Replay"),
            rmcp::model::Tool::new(
                testing::definitions::RUN_ARCHITECTURE_VALIDATION,
                "Validate architecture alignment against the live database schema (schema version + required chapter tables).",
                json_to_schema(serde_json::json!({
                    "type": "object",
                    "properties": {}
                })),
            ).with_title("Testing Run Architecture Validation"),
        ]
    }

    async fn execute_tool(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<crate::api::bridge::tools::ToolOutput, HandlerError> {
        let database = self.context.database.clone();
        match name {
            testing::definitions::RUN_VALIDATION_SUITE => {
                let suite = args
                    .get("suite")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| HandlerError::InvalidParams("missing 'suite'".to_string()))?;
                Ok(testing::execute::execute_run_validation_suite(&database, suite).await)
            }
            testing::definitions::RUN_BENCHMARKS => {
                let category = args
                    .get("category")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| HandlerError::InvalidParams("missing 'category'".to_string()))?;
                Ok(testing::execute::execute_run_benchmarks(&database, category).await)
            }
            testing::definitions::RUN_PERFORMANCE => {
                let operation =
                    args.get("operation")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| {
                            HandlerError::InvalidParams("missing 'operation'".to_string())
                        })?;
                Ok(testing::execute::execute_run_performance(&database, operation).await)
            }
            testing::definitions::GET_TEST_HISTORY => {
                let limit = args.get("limit").and_then(|v| v.as_i64());
                Ok(testing::execute::execute_get_test_history(&database, limit).await)
            }
            testing::definitions::GET_BENCHMARK_HISTORY => {
                let category = args
                    .get("category")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| HandlerError::InvalidParams("missing 'category'".to_string()))?;
                let metric = args
                    .get("metric")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| HandlerError::InvalidParams("missing 'metric'".to_string()))?;
                let limit = args.get("limit").and_then(|v| v.as_i64());
                Ok(testing::execute::execute_get_benchmark_history(
                    &database, category, metric, limit,
                )
                .await)
            }
            testing::definitions::LIST_FAILURES => {
                let limit = args.get("limit").and_then(|v| v.as_i64());
                let unresolved_only = args
                    .get("unresolved_only")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                Ok(
                    testing::execute::execute_list_failures(&database, limit, unresolved_only)
                        .await,
                )
            }
            testing::definitions::RUN_REGRESSION_CHECK => {
                let current_run_id = args
                    .get("current_run_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| {
                        HandlerError::InvalidParams("missing 'current_run_id'".to_string())
                    })?;
                let baseline_run_id = args
                    .get("baseline_run_id")
                    .and_then(|v| v.as_str())
                    .map(|v| v.to_string());
                Ok(testing::execute::execute_run_regression_check(
                    &database,
                    current_run_id,
                    baseline_run_id,
                )
                .await)
            }
            testing::definitions::RUN_REPLAY => {
                let trace_id = args
                    .get("trace_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| HandlerError::InvalidParams("missing 'trace_id'".to_string()))?;
                let steps = args
                    .get("steps")
                    .cloned()
                    .ok_or_else(|| HandlerError::InvalidParams("missing 'steps'".to_string()))?;
                Ok(testing::execute::execute_run_replay(&database, trace_id, &steps).await)
            }
            testing::definitions::RUN_ARCHITECTURE_VALIDATION => {
                Ok(testing::execute::execute_run_architecture_validation(&database).await)
            }
            _ => Err(HandlerError::ToolNotFound(name.to_string())),
        }
    }
}
