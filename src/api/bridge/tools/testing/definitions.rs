//! Testing & Validation tool definitions (constants and schemas).

/// Tool name: run a Chapter 30 validation suite.
pub const RUN_VALIDATION_SUITE: &str = "testing_run_validation_suite";
/// Tool name: run Chapter 30 benchmarks.
pub const RUN_BENCHMARKS: &str = "testing_run_benchmarks";
/// Tool name: run Chapter 30 performance measurements.
pub const RUN_PERFORMANCE: &str = "testing_run_performance";
/// Tool name: list recorded test runs.
pub const GET_TEST_HISTORY: &str = "testing_get_test_history";
/// Tool name: list recorded benchmark measurements.
pub const GET_BENCHMARK_HISTORY: &str = "testing_get_benchmark_history";
/// Tool name: list recorded failures.
pub const LIST_FAILURES: &str = "testing_list_failures";
/// Tool name: detect regressions between test runs.
pub const RUN_REGRESSION_CHECK: &str = "testing_run_regression_check";
/// Tool name: record and replay a cognitive trace.
pub const RUN_REPLAY: &str = "testing_run_replay";
/// Tool name: validate architecture alignment against the live schema.
pub const RUN_ARCHITECTURE_VALIDATION: &str = "testing_run_architecture_validation";

/// Build the nine Testing & Validation tool definitions.
pub fn all() -> Vec<crate::api::mcp::McpTool> {
    macro_rules! desc {
        ($s:expr) => {
            format!("[WORKFLOW: get_workflow + search_memory first] {}", $s)
        };
    }
    vec![
        crate::api::mcp::McpTool {
            name: RUN_VALIDATION_SUITE.to_string(),
            description: desc!(
                "Run a Chapter 30 validation suite: cognitive, failure, security, continuous, architecture, or all."
            ),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "suite": {
                        "type": "string",
                        "description": "Validation suite to run",
                        "enum": ["cognitive", "failure", "security", "continuous", "architecture", "all"]
                    }
                },
                "required": ["suite"]
            }),
        },
        crate::api::mcp::McpTool {
            name: RUN_BENCHMARKS.to_string(),
            description: desc!(
                "Run Chapter 30 benchmarks against the live database: memory, reasoning, tool, learning, or all."
            ),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "category": {
                        "type": "string",
                        "description": "Benchmark category to run",
                        "enum": ["memory", "reasoning", "tool", "learning", "all"]
                    }
                },
                "required": ["category"]
            }),
        },
        crate::api::mcp::McpTool {
            name: RUN_PERFORMANCE.to_string(),
            description: desc!(
                "Run Chapter 30 performance measurements: latency, throughput, database, or all."
            ),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "description": "Performance operation to measure",
                        "enum": ["latency", "throughput", "database", "all"]
                    }
                },
                "required": ["operation"]
            }),
        },
        crate::api::mcp::McpTool {
            name: GET_TEST_HISTORY.to_string(),
            description: desc!("List recent recorded test runs from the test_runs table."),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "limit": {
                        "type": "number",
                        "description": "Maximum number of runs to return (default 20, max 200)",
                        "default": 20
                    }
                }
            }),
        },
        crate::api::mcp::McpTool {
            name: GET_BENCHMARK_HISTORY.to_string(),
            description: desc!("List recorded benchmark measurements for a category and metric."),
            input_schema: serde_json::json!({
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
            }),
        },
        crate::api::mcp::McpTool {
            name: LIST_FAILURES.to_string(),
            description: desc!("List recorded failures, optionally only unresolved ones."),
            input_schema: serde_json::json!({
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
            }),
        },
        crate::api::mcp::McpTool {
            name: RUN_REGRESSION_CHECK.to_string(),
            description: desc!(
                "Detect regressions between a current test run and a baseline run (or the latest earlier run of the same suite)."
            ),
            input_schema: serde_json::json!({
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
            }),
        },
        crate::api::mcp::McpTool {
            name: RUN_REPLAY.to_string(),
            description: desc!(
                "Record a cognitive trace and replay it deterministically on fresh temporary databases."
            ),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "trace_id": {
                        "type": "string",
                        "description": "Unique id for the trace"
                    },
                    "steps": {
                        "type": "array",
                        "description": "Ordered trace steps; each step is an object with 'op' (store_memory, store_experience, record_knowledge) and the fields of the matching TraceStep variant (store_memory: id, content; store_experience: id, goal, result; record_knowledge: id, statement)",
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
            }),
        },
        crate::api::mcp::McpTool {
            name: RUN_ARCHITECTURE_VALIDATION.to_string(),
            description: desc!(
                "Validate architecture alignment against the live database schema (schema version + required chapter tables)."
            ),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
    ]
}
