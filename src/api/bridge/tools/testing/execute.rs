//! Execution logic for the Testing & Validation MCP tools (Chapter 30).
//!
//! Every function drives the real Chapter 30 validation subsystem
//! (`crate::testing`) against the live database: validation suites,
//! benchmarks, performance measurements, history listings, regression
//! detection, deterministic replay, and architecture validation.

use std::sync::Arc;

use serde::Serialize;
use serde_json::{Value, json};

use crate::api::bridge::tools::ToolOutput;
use crate::database::queries::validation;
use crate::database::sqlite::SqliteDatabase;
use crate::testing::architecture_validation::validate_architecture;
use crate::testing::{
    BenchmarkRunner, CognitiveTestRunner, ContinuousValidator, FailureTester, PerformanceTester,
    RegressionDetector, ReplayTester, SecurityTester, TestDataManager, TraceStep, ValidationEngine,
};

/// Default page size for history/failure listing tools.
const DEFAULT_LIST_LIMIT: i64 = 20;

/// Maximum page size for history/failure listing tools.
const MAX_LIST_LIMIT: i64 = 200;

/// Throughput operations for the standalone "throughput" measurement.
const THROUGHPUT_OPERATIONS: usize = 10;

/// Throughput operations inside the aggregated "all" measurement.
const THROUGHPUT_OPERATIONS_ALL: usize = 5;

/// Clamp an optional limit to the supported range (default 20, max 200).
fn clamped_limit(raw: Option<i64>) -> i64 {
    raw.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT)
}

/// Build a validation engine over the given database.
fn engine_for(database: &Arc<SqliteDatabase>) -> Arc<ValidationEngine> {
    Arc::new(ValidationEngine::new(database.clone()))
}

/// Serialize a report into a successful tool output.
fn success_report<T: Serialize>(value: &T) -> ToolOutput {
    match serde_json::to_value(value) {
        Ok(data) => ToolOutput::success(data),
        Err(err) => ToolOutput::error(format!("cannot serialize validation report: {err}")),
    }
}

/// Read a required string field from a JSON step object.
fn step_field(
    object: &serde_json::Map<String, Value>,
    key: &str,
    index: usize,
) -> Result<String, String> {
    object
        .get(key)
        .and_then(|value| value.as_str())
        .map(|value| value.to_string())
        .ok_or_else(|| format!("step {index} is missing the '{key}' field"))
}

/// Parse the raw steps array into real `TraceStep` values.
///
/// Each step is an object whose `op` selects the variant and whose
/// remaining fields mirror the variant's serde field names:
/// `store_memory` (id, content), `store_experience` (id, goal, result),
/// `record_knowledge` (id, statement).
fn parse_trace_steps(raw: &Value) -> Result<Vec<TraceStep>, String> {
    let items = raw
        .as_array()
        .ok_or_else(|| "steps must be an array of step objects".to_string())?;
    let mut steps: Vec<TraceStep> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let object = item
            .as_object()
            .ok_or_else(|| format!("step {index} is not an object"))?;
        let op = object
            .get("op")
            .and_then(|value| value.as_str())
            .ok_or_else(|| format!("step {index} is missing the 'op' field"))?;
        let step = match op {
            "store_memory" => TraceStep::StoreMemory {
                id: step_field(object, "id", index)?,
                content: step_field(object, "content", index)?,
            },
            "store_experience" => TraceStep::StoreExperience {
                id: step_field(object, "id", index)?,
                goal: step_field(object, "goal", index)?,
                result: step_field(object, "result", index)?,
            },
            "record_knowledge" => TraceStep::RecordKnowledge {
                id: step_field(object, "id", index)?,
                statement: step_field(object, "statement", index)?,
            },
            other => {
                return Err(format!(
                    "unknown op '{other}' at step {index}; valid ops: store_memory, store_experience, record_knowledge"
                ));
            }
        };
        steps.push(step);
    }
    Ok(steps)
}

/// Run one named validation suite and return its serialized report.
fn run_single_suite(engine: &Arc<ValidationEngine>, suite: &str) -> Result<Value, String> {
    match suite {
        "cognitive" => {
            let runner = CognitiveTestRunner::new(engine.clone());
            let report = runner.run_all().map_err(|err| err.to_string())?;
            Ok(serde_json::to_value(report).map_err(|err| err.to_string())?)
        }
        "failure" => {
            let tester = FailureTester::new(engine.clone());
            let report = tester.run_all().map_err(|err| err.to_string())?;
            Ok(serde_json::to_value(report).map_err(|err| err.to_string())?)
        }
        "security" => {
            let tester = SecurityTester::new(engine.clone());
            let report = tester.run_all().map_err(|err| err.to_string())?;
            Ok(serde_json::to_value(report).map_err(|err| err.to_string())?)
        }
        "continuous" => {
            let validator = ContinuousValidator::new(engine.clone());
            let report = validator.run_cycle().map_err(|err| err.to_string())?;
            Ok(serde_json::to_value(report).map_err(|err| err.to_string())?)
        }
        "architecture" => {
            let conn = engine.connection().map_err(|err| err.to_string())?;
            let validator = validate_architecture(&conn);
            let checks: Vec<Value> = validator
                .get_checks()
                .iter()
                .map(|check| {
                    json!({
                        "component": check.component,
                        "status": check.status.label(),
                        "details": check.details,
                        "timestamp": check.timestamp,
                    })
                })
                .collect();
            Ok(json!({
                "checks": checks,
                "is_aligned": validator.is_aligned(),
                "missing_components": validator.get_missing_components(),
                "major_deviations": validator.get_major_deviations(),
            }))
        }
        other => Err(format!(
            "unknown suite '{other}'; valid values: cognitive, failure, security, continuous, architecture, all"
        )),
    }
}

/// Run a validation suite: one named suite, or all five aggregated.
pub async fn execute_run_validation_suite(
    database: &Arc<SqliteDatabase>,
    suite: &str,
) -> ToolOutput {
    let engine = engine_for(database);
    if suite == "all" {
        const SUITES: [&str; 5] = [
            "cognitive",
            "failure",
            "security",
            "continuous",
            "architecture",
        ];
        let mut results = serde_json::Map::new();
        let mut successes = 0usize;
        for name in SUITES {
            match run_single_suite(&engine, name) {
                Ok(report) => {
                    successes += 1;
                    results.insert(name.to_string(), report);
                }
                Err(err) => {
                    results.insert(name.to_string(), json!({ "error": err }));
                }
            }
        }
        return ToolOutput::success(json!({
            "suite": "all",
            "successes": successes,
            "failed": SUITES.len() - successes,
            "suites": results,
        }));
    }
    match run_single_suite(&engine, suite) {
        Ok(report) => ToolOutput::success(json!({ "suite": suite, "report": report })),
        Err(err) => ToolOutput::error(err),
    }
}

/// Run benchmarks for one category, or all four aggregated.
pub async fn execute_run_benchmarks(database: &Arc<SqliteDatabase>, category: &str) -> ToolOutput {
    let engine = engine_for(database);
    let runner = BenchmarkRunner::new(engine);

    if category != "all" {
        let result = match category {
            "memory" => runner.run_memory_benchmark(),
            "reasoning" => runner.run_reasoning_benchmark(),
            "tool" => runner.run_tool_benchmark(),
            "learning" => runner.run_learning_benchmark(),
            other => {
                return ToolOutput::error(format!(
                    "unknown category '{other}'; valid values: memory, reasoning, tool, learning, all"
                ));
            }
        };
        return match result {
            Ok(report) => success_report(&report),
            Err(err) => ToolOutput::error(format!("benchmark {category} failed: {err}")),
        };
    }

    let mut results: Vec<Value> = Vec::new();
    let mut errors: Vec<Value> = Vec::new();
    for (name, outcome) in [
        ("memory", runner.run_memory_benchmark()),
        ("reasoning", runner.run_reasoning_benchmark()),
        ("tool", runner.run_tool_benchmark()),
        ("learning", runner.run_learning_benchmark()),
    ] {
        match outcome {
            Ok(report) => results.push(json!({ "category": name, "result": report })),
            Err(err) => errors.push(json!({ "category": name, "error": err.to_string() })),
        }
    }
    ToolOutput::success(json!({
        "category": "all",
        "results": results,
        "errors": errors,
    }))
}

/// Run performance measurements: one operation, or all three aggregated.
pub async fn execute_run_performance(
    database: &Arc<SqliteDatabase>,
    operation: &str,
) -> ToolOutput {
    let engine = engine_for(database);
    let tester = PerformanceTester::new(engine);

    let measure = match operation {
        "latency" => tester.measure_response_latency(),
        "throughput" => tester.measure_throughput(THROUGHPUT_OPERATIONS),
        "database" => tester.measure_database_performance(),
        "all" => {
            let mut measurements: Vec<Value> = Vec::new();
            let mut errors: Vec<Value> = Vec::new();
            for (name, outcome) in [
                ("latency", tester.measure_response_latency()),
                (
                    "throughput",
                    tester.measure_throughput(THROUGHPUT_OPERATIONS_ALL),
                ),
                ("database", tester.measure_database_performance()),
            ] {
                match outcome {
                    Ok(report) => {
                        measurements.push(json!({ "operation": name, "measurement": report }))
                    }
                    Err(err) => errors.push(json!({ "operation": name, "error": err.to_string() })),
                }
            }
            return ToolOutput::success(json!({
                "operation": "all",
                "measurements": measurements,
                "errors": errors,
            }));
        }
        other => {
            return ToolOutput::error(format!(
                "unknown operation '{other}'; valid values: latency, throughput, database, all"
            ));
        }
    };
    match measure {
        Ok(report) => ToolOutput::success(json!({ "operation": operation, "measurement": report })),
        Err(err) => ToolOutput::error(format!("performance operation {operation} failed: {err}")),
    }
}

/// List recent test runs.
pub async fn execute_get_test_history(
    database: &Arc<SqliteDatabase>,
    limit: Option<i64>,
) -> ToolOutput {
    let engine = engine_for(database);
    let effective_limit = clamped_limit(limit);
    match engine.connection() {
        Ok(conn) => match validation::list_test_runs(&conn, effective_limit) {
            Ok(runs) => ToolOutput::success(json!({
                "limit": effective_limit,
                "count": runs.len(),
                "runs": runs,
            })),
            Err(err) => ToolOutput::error(format!("cannot list test runs: {err}")),
        },
        Err(err) => ToolOutput::error(format!("cannot open database: {err}")),
    }
}

/// List recorded benchmark measurements for a category and metric.
pub async fn execute_get_benchmark_history(
    database: &Arc<SqliteDatabase>,
    category: &str,
    metric: &str,
    limit: Option<i64>,
) -> ToolOutput {
    let engine = engine_for(database);
    let effective_limit = clamped_limit(limit);
    let runner = BenchmarkRunner::new(engine);
    match runner.list_benchmarks(category, metric, effective_limit) {
        Ok(records) => ToolOutput::success(json!({
            "category": category,
            "metric": metric,
            "limit": effective_limit,
            "count": records.len(),
            "records": records,
        })),
        Err(err) => ToolOutput::error(format!("cannot list benchmarks: {err}")),
    }
}

/// List recorded failures.
pub async fn execute_list_failures(
    database: &Arc<SqliteDatabase>,
    limit: Option<i64>,
    unresolved_only: bool,
) -> ToolOutput {
    let engine = engine_for(database);
    let effective_limit = clamped_limit(limit);
    match engine.connection() {
        Ok(conn) => match validation::list_failures(&conn, effective_limit, unresolved_only) {
            Ok(failures) => ToolOutput::success(json!({
                "limit": effective_limit,
                "unresolved_only": unresolved_only,
                "count": failures.len(),
                "failures": failures,
            })),
            Err(err) => ToolOutput::error(format!("cannot list failures: {err}")),
        },
        Err(err) => ToolOutput::error(format!("cannot open database: {err}")),
    }
}

/// Detect regressions between a current run and a baseline run.
pub async fn execute_run_regression_check(
    database: &Arc<SqliteDatabase>,
    current_run_id: &str,
    baseline_run_id: Option<String>,
) -> ToolOutput {
    let engine = engine_for(database);
    let detector = RegressionDetector::new(engine);
    match detector.detect(baseline_run_id, current_run_id.to_string()) {
        Ok(report) => success_report(&report),
        Err(err) => ToolOutput::error(format!("regression check failed: {err}")),
    }
}

/// Record a cognitive trace and replay it on fresh temporary databases.
pub async fn execute_run_replay(
    database: &Arc<SqliteDatabase>,
    trace_id: &str,
    steps: &Value,
) -> ToolOutput {
    let parsed_steps = match parse_trace_steps(steps) {
        Ok(parsed) => parsed,
        Err(err) => return ToolOutput::error(err),
    };

    let engine = engine_for(database);
    // Scenario files live beside the database file under test_data/ (the
    // location is centralized in the deployment path manager).
    let base_dir = match crate::deployment::paths::PathManager::new() {
        Ok(pm) => pm.test_data_dir(),
        Err(e) => {
            tracing::debug!("test_data dir falling back to OS temp dir: {e}");
            std::env::temp_dir().join("robot_brain_test_data")
        }
    };
    let data = match TestDataManager::new(base_dir) {
        Ok(manager) => Arc::new(manager),
        Err(err) => {
            return ToolOutput::error(format!("cannot initialize test data manager: {err}"));
        }
    };
    let tester = ReplayTester::new(engine, data);

    let trace_path = match tester.record_trace(trace_id, parsed_steps) {
        Ok(path) => path,
        Err(err) => return ToolOutput::error(format!("cannot record trace: {err}")),
    };
    match tester.replay(trace_id, trace_path) {
        Ok(report) => success_report(&report),
        Err(err) => ToolOutput::error(format!("replay failed: {err}")),
    }
}

/// Validate architecture alignment against the live database schema.
pub async fn execute_run_architecture_validation(database: &Arc<SqliteDatabase>) -> ToolOutput {
    let engine = engine_for(database);
    match engine.connection() {
        Ok(conn) => {
            let validator = validate_architecture(&conn);
            let checks: Vec<Value> = validator
                .get_checks()
                .iter()
                .map(|check| {
                    json!({
                        "component": check.component,
                        "status": check.status.label(),
                        "details": check.details,
                        "timestamp": check.timestamp,
                    })
                })
                .collect();
            ToolOutput::success(json!({
                "checks": checks,
                "is_aligned": validator.is_aligned(),
                "missing_components": validator.get_missing_components(),
                "major_deviations": validator.get_major_deviations(),
            }))
        }
        Err(err) => ToolOutput::error(format!("cannot open database: {err}")),
    }
}
