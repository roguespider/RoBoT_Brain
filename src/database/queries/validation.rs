// src/database/queries/validation.rs
//! Query functions for the Chapter 30 Testing and Validation Architecture tables.
//!
//! Per Architecture §30.26 Validation Database (RoBoT Architecture v0.0.2.md):
//! testing history is stored in six tables:
//! - test_runs: one record per test suite execution
//! - test_results: individual test case outcomes within a run
//! - benchmarks: category/metric measurements recorded over time
//! - failures: recorded failures with resolution tracking
//! - experiments: hypothesis-driven improvement experiments
//! - regressions: metric degradations detected between runs

use anyhow::{Result, anyhow};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

/// A recorded test run from the `test_runs` table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestRunRecord {
    /// Run identifier.
    pub id: String,
    /// Test suite name.
    pub suite: String,
    /// Run category.
    pub category: String,
    /// What triggered the run (e.g. manual, schedule, hook).
    pub trigger_source: String,
    /// Run status (running, passed, failed).
    pub status: String,
    /// Total number of tests in the run.
    pub total: i64,
    /// Number of tests that passed.
    pub passed: i64,
    /// Number of tests that failed.
    pub failed: i64,
    /// Wall-clock duration in milliseconds.
    pub duration_ms: Option<i64>,
    /// Run start timestamp.
    pub started_at: String,
    /// Run finish timestamp.
    pub finished_at: Option<String>,
    /// JSON metadata string.
    pub metadata: Option<String>,
}

/// A grouped summary of test runs by suite, category, and status.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestRunSummary {
    /// Test suite name.
    pub suite: String,
    /// Run category.
    pub category: String,
    /// Run status (running, passed, failed).
    pub status: String,
    /// Number of runs in this group.
    pub run_count: i64,
}

/// A recorded benchmark measurement from the `benchmarks` table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkRecord {
    /// Benchmark record identifier.
    pub id: String,
    /// Benchmark category (memory, reasoning, tool, learning).
    pub category: String,
    /// Metric name being measured.
    pub metric: String,
    /// Measured value.
    pub value: f64,
    /// Baseline value the measurement was compared against.
    pub baseline: Option<f64>,
    /// Percentage difference from baseline.
    pub delta_pct: Option<f64>,
    /// JSON configuration string.
    pub config: Option<String>,
    /// Measurement timestamp.
    pub recorded_at: String,
}

/// A recorded failure from the `failures` table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailureRecord {
    /// Failure identifier.
    pub id: String,
    /// Failure category.
    pub category: String,
    /// Subsystem that produced the failure.
    pub subsystem: String,
    /// Error message text.
    pub error_message: String,
    /// Context information around the failure.
    pub context: Option<String>,
    /// Whether the failure has been resolved (0 or 1).
    pub resolved: i64,
    /// Resolution timestamp.
    pub resolved_at: Option<String>,
    /// Creation timestamp.
    pub created_at: String,
}

/// A recorded experiment from the `experiments` table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperimentRecord {
    /// Experiment identifier.
    pub id: String,
    /// Hypothesis being tested.
    pub hypothesis: String,
    /// Experiment description.
    pub description: Option<String>,
    /// Metric value before the change.
    pub metric_before: Option<f64>,
    /// Metric value after the change.
    pub metric_after: Option<f64>,
    /// Percentage improvement (after vs before).
    pub improvement_pct: Option<f64>,
    /// Decision (pending, accept, reject).
    pub decision: String,
    /// Experiment start timestamp.
    pub started_at: String,
    /// Experiment finish timestamp.
    pub finished_at: Option<String>,
}

/// A recorded regression from the `regressions` table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegressionRecord {
    /// Regression identifier.
    pub id: String,
    /// Run used as the baseline comparison.
    pub baseline_run_id: Option<String>,
    /// Run in which the degradation was detected.
    pub current_run_id: Option<String>,
    /// Test name the regression belongs to.
    pub test_name: String,
    /// Metric that regressed.
    pub metric: String,
    /// Metric value in the baseline run.
    pub baseline_value: Option<f64>,
    /// Metric value in the current run.
    pub current_value: Option<f64>,
    /// Percentage change (current vs baseline).
    pub delta_pct: Option<f64>,
    /// Severity level (info, warning, critical).
    pub severity: String,
    /// Whether the regression has been resolved (0 or 1).
    pub resolved: i64,
    /// Creation timestamp.
    pub created_at: String,
}

/// Record a new test run as running.
///
/// The run starts in the `running` status with zeroed counters; call
/// [`finish_test_run`] to close it out with final results.
pub fn record_test_run(
    conn: &Connection,
    run_id: &str,
    suite: &str,
    category: &str,
    trigger_source: &str,
) -> Result<()> {
    conn.execute(
        "INSERT INTO test_runs (id, suite, category, trigger_source) \
         VALUES (?1, ?2, ?3, ?4)",
        params![run_id, suite, category, trigger_source],
    )?;
    Ok(())
}

/// Parameters for [`finish_test_run`]: the final status and counters
/// for a test run being closed out.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FinishTestRunParams {
    /// Run identifier to finish.
    pub run_id: String,
    /// Final run status (running, passed, failed).
    pub status: String,
    /// Total number of tests in the run.
    pub total: i64,
    /// Number of tests that passed.
    pub passed: i64,
    /// Number of tests that failed.
    pub failed: i64,
    /// Wall-clock duration in milliseconds.
    pub duration_ms: i64,
    /// JSON metadata string (empty when none).
    pub metadata: String,
}

/// Finish a test run with its final status and counters.
///
/// Sets `finished_at` to the current time and returns an error if no
/// test run exists with the given id.
pub fn finish_test_run(conn: &Connection, p: &FinishTestRunParams) -> Result<()> {
    let updated = conn.execute(
        "UPDATE test_runs \
         SET status = ?1, total = ?2, passed = ?3, failed = ?4, \
             duration_ms = ?5, metadata = ?6, finished_at = datetime('now') \
         WHERE id = ?7",
        params![
            p.status,
            p.total,
            p.passed,
            p.failed,
            p.duration_ms,
            p.metadata,
            p.run_id
        ],
    )?;
    if updated == 0 {
        return Err(anyhow!(
            "Cannot finish test run: no test run found with id {}",
            p.run_id
        ));
    }
    Ok(())
}

/// List recent test runs, newest first.
pub fn list_test_runs(conn: &Connection, limit: i64) -> Result<Vec<TestRunRecord>> {
    let mut stmt = conn.prepare(
        "SELECT id, suite, category, trigger_source, status, total, passed, failed, \
         duration_ms, started_at, finished_at, metadata \
         FROM test_runs ORDER BY started_at DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit], |row| {
        Ok(TestRunRecord {
            id: row.get(0)?,
            suite: row.get(1)?,
            category: row.get(2)?,
            trigger_source: row.get(3)?,
            status: row.get(4)?,
            total: row.get(5)?,
            passed: row.get(6)?,
            failed: row.get(7)?,
            duration_ms: row.get(8)?,
            started_at: row.get(9)?,
            finished_at: row.get(10)?,
            metadata: row.get(11)?,
        })
    })?;
    let mut runs = Vec::new();
    for row in rows {
        runs.push(row?);
    }
    Ok(runs)
}

/// Get a single test run by id.
pub fn get_test_run(conn: &Connection, run_id: &str) -> Result<Option<TestRunRecord>> {
    let mut stmt = conn.prepare(
        "SELECT id, suite, category, trigger_source, status, total, passed, failed, \
         duration_ms, started_at, finished_at, metadata \
         FROM test_runs WHERE id = ?1",
    )?;
    let mut rows = stmt.query(params![run_id])?;
    if let Some(row) = rows.next()? {
        Ok(Some(TestRunRecord {
            id: row.get(0)?,
            suite: row.get(1)?,
            category: row.get(2)?,
            trigger_source: row.get(3)?,
            status: row.get(4)?,
            total: row.get(5)?,
            passed: row.get(6)?,
            failed: row.get(7)?,
            duration_ms: row.get(8)?,
            started_at: row.get(9)?,
            finished_at: row.get(10)?,
            metadata: row.get(11)?,
        }))
    } else {
        Ok(None)
    }
}

/// Summarize test runs for a suite, grouped by suite, category, and status.
pub fn run_summary(conn: &Connection, suite: &str, limit: i64) -> Result<Vec<TestRunSummary>> {
    let mut stmt = conn.prepare(
        "SELECT suite, category, status, COUNT(*) AS run_count \
         FROM test_runs WHERE suite = ?1 \
         GROUP BY suite, category, status \
         ORDER BY run_count DESC, suite, category, status \
         LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![suite, limit], |row| {
        Ok(TestRunSummary {
            suite: row.get(0)?,
            category: row.get(1)?,
            status: row.get(2)?,
            run_count: row.get(3)?,
        })
    })?;
    let mut summaries = Vec::new();
    for row in rows {
        summaries.push(row?);
    }
    Ok(summaries)
}

/// Parameters for [`record_test_result`]: one test case outcome
/// within a test run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestResultParams {
    /// Result row identifier.
    pub result_id: String,
    /// Test run this result belongs to.
    pub run_id: String,
    /// Test case name.
    pub test_name: String,
    /// Test case category.
    pub category: String,
    /// Result status (passed, failed).
    pub status: String,
    /// Wall-clock duration in milliseconds (None when not measured).
    pub duration_ms: Option<i64>,
    /// Error message when the test case failed.
    pub error_message: Option<String>,
    /// Free-form details about the result.
    pub details: Option<String>,
}

/// Record an individual test case result within a run.
pub fn record_test_result(conn: &Connection, p: &TestResultParams) -> Result<()> {
    conn.execute(
        "INSERT INTO test_results \
         (id, run_id, test_name, category, status, duration_ms, error_message, details) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            p.result_id,
            p.run_id,
            p.test_name,
            p.category,
            p.status,
            p.duration_ms,
            p.error_message,
            p.details
        ],
    )?;
    Ok(())
}

/// Record a benchmark measurement.
///
/// Computes `delta_pct` from the baseline when the baseline is present
/// and non-zero; otherwise `delta_pct` is stored as NULL.
pub fn record_benchmark(
    conn: &Connection,
    benchmark_id: &str,
    category: &str,
    metric: &str,
    value: f64,
    baseline: Option<f64>,
) -> Result<()> {
    let delta_pct = match baseline {
        Some(base) if base.abs() > f64::EPSILON => Some((value - base) / base * 100.0),
        _ => None,
    };
    conn.execute(
        "INSERT INTO benchmarks (id, category, metric, value, baseline, delta_pct) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![benchmark_id, category, metric, value, baseline, delta_pct],
    )?;
    Ok(())
}

/// List recent benchmark measurements for a category and metric, newest first.
pub fn list_benchmarks(
    conn: &Connection,
    category: &str,
    metric: &str,
    limit: i64,
) -> Result<Vec<BenchmarkRecord>> {
    query_benchmarks(conn, category, metric, limit, false)
}

/// List benchmark measurements for a category and metric, oldest first,
/// suitable for trend analysis.
pub fn benchmark_trend(
    conn: &Connection,
    category: &str,
    metric: &str,
    limit: i64,
) -> Result<Vec<BenchmarkRecord>> {
    query_benchmarks(conn, category, metric, limit, true)
}

/// Query benchmark records for a category and metric in the given order.
fn query_benchmarks(
    conn: &Connection,
    category: &str,
    metric: &str,
    limit: i64,
    ascending: bool,
) -> Result<Vec<BenchmarkRecord>> {
    let order = if ascending { "ASC" } else { "DESC" };
    let sql = format!(
        "SELECT id, category, metric, value, baseline, delta_pct, config, recorded_at \
         FROM benchmarks WHERE category = ?1 AND metric = ?2 \
         ORDER BY recorded_at {order}, id {order} LIMIT ?3"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![category, metric, limit], |row| {
        Ok(BenchmarkRecord {
            id: row.get(0)?,
            category: row.get(1)?,
            metric: row.get(2)?,
            value: row.get(3)?,
            baseline: row.get(4)?,
            delta_pct: row.get(5)?,
            config: row.get(6)?,
            recorded_at: row.get(7)?,
        })
    })?;
    let mut records = Vec::new();
    for row in rows {
        records.push(row?);
    }
    Ok(records)
}

/// Record a failure in a subsystem.
pub fn record_failure(
    conn: &Connection,
    failure_id: &str,
    category: &str,
    subsystem: &str,
    error_message: &str,
    context: Option<&str>,
) -> Result<()> {
    conn.execute(
        "INSERT INTO failures (id, category, subsystem, error_message, context) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![failure_id, category, subsystem, error_message, context],
    )?;
    Ok(())
}

/// List recent failures, newest first.
///
/// When `unresolved_only` is true, only failures with `resolved = 0`
/// are returned.
pub fn list_failures(
    conn: &Connection,
    limit: i64,
    unresolved_only: bool,
) -> Result<Vec<FailureRecord>> {
    let where_clause = if unresolved_only {
        " WHERE resolved = 0"
    } else {
        ""
    };
    let sql = format!(
        "SELECT id, category, subsystem, error_message, context, resolved, \
         resolved_at, created_at FROM failures{where_clause} \
         ORDER BY created_at DESC LIMIT ?1"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![limit], |row| {
        Ok(FailureRecord {
            id: row.get(0)?,
            category: row.get(1)?,
            subsystem: row.get(2)?,
            error_message: row.get(3)?,
            context: row.get(4)?,
            resolved: row.get(5)?,
            resolved_at: row.get(6)?,
            created_at: row.get(7)?,
        })
    })?;
    let mut failures = Vec::new();
    for row in rows {
        failures.push(row?);
    }
    Ok(failures)
}

/// Mark a failure as resolved.
///
/// Sets `resolved = 1` and `resolved_at` to the current time; returns an
/// error if no failure exists with the given id.
pub fn resolve_failure(conn: &Connection, failure_id: &str) -> Result<()> {
    let updated = conn.execute(
        "UPDATE failures SET resolved = 1, resolved_at = datetime('now') WHERE id = ?1",
        params![failure_id],
    )?;
    if updated == 0 {
        return Err(anyhow!(
            "Cannot resolve failure: no failure found with id {failure_id}"
        ));
    }
    Ok(())
}

/// Record a new experiment as pending.
pub fn record_experiment(
    conn: &Connection,
    experiment_id: &str,
    hypothesis: &str,
    description: Option<&str>,
) -> Result<()> {
    conn.execute(
        "INSERT INTO experiments (id, hypothesis, description) \
         VALUES (?1, ?2, ?3)",
        params![experiment_id, hypothesis, description],
    )?;
    Ok(())
}

/// Finish an experiment with measured metrics and a decision.
///
/// Computes `improvement_pct` from the before/after metrics when both are
/// present and the before value is non-zero; sets `finished_at` to the
/// current time. Returns an error if no experiment exists with the given id.
pub fn finish_experiment(
    conn: &Connection,
    experiment_id: &str,
    metric_before: Option<f64>,
    metric_after: Option<f64>,
    decision: &str,
) -> Result<()> {
    let improvement_pct = match (metric_before, metric_after) {
        (Some(before), Some(after)) if before.abs() > f64::EPSILON => {
            Some((after - before) / before * 100.0)
        }
        _ => None,
    };
    let updated = conn.execute(
        "UPDATE experiments \
         SET metric_before = ?1, metric_after = ?2, improvement_pct = ?3, \
             decision = ?4, finished_at = datetime('now') \
         WHERE id = ?5",
        params![
            metric_before,
            metric_after,
            improvement_pct,
            decision,
            experiment_id
        ],
    )?;
    if updated == 0 {
        return Err(anyhow!(
            "Cannot finish experiment: no experiment found with id {experiment_id}"
        ));
    }
    Ok(())
}

/// List recent experiments, newest first.
pub fn list_experiments(conn: &Connection, limit: i64) -> Result<Vec<ExperimentRecord>> {
    let mut stmt = conn.prepare(
        "SELECT id, hypothesis, description, metric_before, metric_after, \
         improvement_pct, decision, started_at, finished_at \
         FROM experiments ORDER BY started_at DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit], |row| {
        Ok(ExperimentRecord {
            id: row.get(0)?,
            hypothesis: row.get(1)?,
            description: row.get(2)?,
            metric_before: row.get(3)?,
            metric_after: row.get(4)?,
            improvement_pct: row.get(5)?,
            decision: row.get(6)?,
            started_at: row.get(7)?,
            finished_at: row.get(8)?,
        })
    })?;
    let mut experiments = Vec::new();
    for row in rows {
        experiments.push(row?);
    }
    Ok(experiments)
}

/// Parameters for [`record_regression`]: the two runs being compared
/// and the degraded metric observed between them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegressionParams {
    /// Regression row identifier.
    pub regression_id: String,
    /// Baseline run id (None when the comparison has no explicit baseline).
    pub baseline_run_id: Option<String>,
    /// Current run id (None when the comparison has no explicit current run).
    pub current_run_id: Option<String>,
    /// Test case name the regression applies to.
    pub test_name: String,
    /// Degraded metric name (e.g. status, duration_ms).
    pub metric: String,
    /// Metric value in the baseline run.
    pub baseline_value: Option<f64>,
    /// Metric value in the current run.
    pub current_value: Option<f64>,
    /// Regression severity (e.g. critical, warning).
    pub severity: String,
}

/// Record a detected regression between a baseline and a current run.
///
/// Computes `delta_pct` from the baseline/current metric values when both
/// are present and the baseline value is non-zero.
pub fn record_regression(conn: &Connection, p: &RegressionParams) -> Result<()> {
    let delta_pct = match (p.baseline_value, p.current_value) {
        (Some(base), Some(current)) if base.abs() > f64::EPSILON => {
            Some((current - base) / base * 100.0)
        }
        _ => None,
    };
    conn.execute(
        "INSERT INTO regressions \
         (id, baseline_run_id, current_run_id, test_name, metric, \
          baseline_value, current_value, delta_pct, severity) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            p.regression_id,
            p.baseline_run_id,
            p.current_run_id,
            p.test_name,
            p.metric,
            p.baseline_value,
            p.current_value,
            delta_pct,
            p.severity
        ],
    )?;
    Ok(())
}

/// List recent regressions, newest first.
///
/// When `unresolved_only` is true, only regressions with `resolved = 0`
/// are returned.
pub fn list_regressions(
    conn: &Connection,
    limit: i64,
    unresolved_only: bool,
) -> Result<Vec<RegressionRecord>> {
    let where_clause = if unresolved_only {
        " WHERE resolved = 0"
    } else {
        ""
    };
    let sql = format!(
        "SELECT id, baseline_run_id, current_run_id, test_name, metric, \
         baseline_value, current_value, delta_pct, severity, resolved, created_at \
         FROM regressions{where_clause} ORDER BY created_at DESC LIMIT ?1"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![limit], |row| {
        Ok(RegressionRecord {
            id: row.get(0)?,
            baseline_run_id: row.get(1)?,
            current_run_id: row.get(2)?,
            test_name: row.get(3)?,
            metric: row.get(4)?,
            baseline_value: row.get(5)?,
            current_value: row.get(6)?,
            delta_pct: row.get(7)?,
            severity: row.get(8)?,
            resolved: row.get(9)?,
            created_at: row.get(10)?,
        })
    })?;
    let mut regressions = Vec::new();
    for row in rows {
        regressions.push(row?);
    }
    Ok(regressions)
}
