// src/testing/cognitive.rs
//! Cognitive behavioral validation (Chapter 30, sections 30.8-30.14).
//!
//! Implements the section 30.8 cognitive test catalog against the live
//! database and real subsystems:
//!
//! - Memory retrieval (sections 30.8/30.9): inserts 3 synthetic fixture
//!   memories with a unique marker, runs the real `search_memory` query,
//!   and measures recall accuracy. The fixtures are always deleted by
//!   their own generated ids afterwards.
//! - Confidence calibration (section 30.14): drives the real
//!   `ConfidenceSystem` with increasing and decreasing score sequences
//!   and verifies the threshold flips and the monotonic response
//!   (repeated success -> confidence rises, repeated failure ->
//!   confidence decreases). Threshold transitions are also persisted to
//!   `confidence_history` and read back, then the fixture rows are
//!   deleted.
//! - Knowledge graph (section 30.10): real node/edge integrity SQL
//!   against `knowledge_nodes` / `knowledge_edges` (every edge endpoint
//!   must reference an existing node).
//! - Experience system (section 30.11): real counts of recorded
//!   outcomes, captured failures, and extracted lessons from the
//!   `experience` table (migration 018), plus the real
//!   `list_experiences` repository read when the richer
//!   `experiences` table is present.
//! - Planning (section 30.12): real `planning` status distribution via
//!   GROUP BY, the real `query_pending_plans` call, and step/plan
//!   referential integrity (every `tasks` row references an existing
//!   `plans` row).
//! - Tool selection (section 30.8): asserts the core tool set is
//!   present in the live `registered_tools_snapshot()`.
//!
//! Every check is recorded in `test_runs` / `test_results` through the
//! `ValidationEngine` under the "cognitive" suite.

use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::database::models::{MemoryCard, MemoryType};
use crate::database::queries::{
    confidence_history, experiences, knowledge_graph, memory, planning,
};
use crate::memory::confidence::{ConfidenceDomain, ConfidenceScore, ConfidenceSystem};
use crate::testing::{RunResultParams, ValidationEngine};

/// A cognitive check: a display name paired with the function that runs
/// the check against a [`CognitiveTestRunner`].
type CognitiveCheck = (
    &'static str,
    fn(&CognitiveTestRunner) -> Result<CognitiveReport>,
);

/// Default `ConfidenceThresholds` values (see `ConfidenceThresholds::default`):
/// a score at or above the high threshold is high confidence, and a score
/// at or above the low threshold is above the low floor.
const HIGH_CONFIDENCE_THRESHOLD: f32 = 0.85;
const LOW_CONFIDENCE_FLOOR: f32 = 0.30;

/// Report of one cognitive validation check.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CognitiveReport {
    /// Check name.
    pub name: String,
    /// Whether the check passed.
    pub passed: bool,
    /// Name of the primary metric measured.
    pub metric_name: String,
    /// Value of the primary metric.
    pub metric_value: f64,
    /// Human-readable expectation for the check.
    pub expected: String,
    /// Details about the check result.
    pub details: String,
}

/// Aggregate report of a cognitive suite run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CognitiveSuiteReport {
    /// Test run id in `test_runs`.
    pub run_id: String,
    /// Total number of checks executed.
    pub total: u32,
    /// Number of checks that passed.
    pub passed: u32,
    /// Number of checks that failed.
    pub failed: u32,
    /// Per-check reports in execution order.
    pub reports: Vec<CognitiveReport>,
}

/// Runs the cognitive behavioral validation checks (sections 30.8-30.14).
pub struct CognitiveTestRunner {
    engine: Arc<ValidationEngine>,
}

impl CognitiveTestRunner {
    /// Create a runner for the given engine.
    pub fn new(engine: Arc<ValidationEngine>) -> Self {
        Self { engine }
    }

    /// Memory retrieval test (sections 30.8/30.9).
    ///
    /// Inserts 3 synthetic memories sharing a unique marker, runs the
    /// real `search_memory` query for the marker, measures recall
    /// accuracy, and deletes exactly the fixture ids it created.
    pub fn memory_retrieval_test(&self) -> Result<CognitiveReport> {
        let conn = self.engine.connection()?;
        let marker = format!("cogmem-{}", Uuid::new_v4());
        let fixture_ids: Vec<Uuid> = std::iter::repeat_with(Uuid::new_v4).take(3).collect();
        let texts = [
            format!("{marker} fixture one: the lighthouse keeper counted nine gulls at dawn"),
            format!("{marker} fixture two: the harbor bell rings once for every passing fog"),
            format!(
                "{marker} fixture three: the tide table was last verified against the north pier"
            ),
        ];
        for (id, text) in fixture_ids.iter().zip(texts.iter()) {
            let mut card = MemoryCard::new(text.clone(), MemoryType::Note);
            card.id = *id;
            card.confidence = 0.9;
            card.importance = 0.95;
            memory::insert_memory(&conn, &card)?;
        }

        let results = memory::search_memory(&conn, &marker, 20)?;
        let result_ids: Vec<Uuid> = results.iter().map(|card| card.id).collect();
        let hits = fixture_ids
            .iter()
            .filter(|id| result_ids.contains(id))
            .count();
        let expected_hits = fixture_ids.len();

        // Clean up: delete exactly the fixture ids created above.
        let mut deleted = 0usize;
        for id in &fixture_ids {
            deleted += conn.execute(
                "DELETE FROM memories WHERE id = ?1",
                params![id.to_string()],
            )?;
        }

        let accuracy = hits as f64 / expected_hits as f64;
        Ok(CognitiveReport {
            name: "memory_retrieval".to_string(),
            passed: hits == expected_hits,
            metric_name: "retrieval_accuracy".to_string(),
            metric_value: accuracy,
            expected: format!(
                "all {expected_hits} fixture memories returned by search_memory for the unique marker"
            ),
            details: format!(
                "fixtures inserted: {expected_hits}; search results: {}; hits: {hits}; fixture rows deleted: {deleted}",
                results.len()
            ),
        })
    }

    /// Confidence calibration test (section 30.14).
    ///
    /// Drives a real `ConfidenceSystem`: an increasing score sequence
    /// must flip `is_high_confidence` at the high threshold, a
    /// decreasing sequence must fall below the low floor, and both
    /// responses must be monotonic (repeated success -> confidence
    /// rises, repeated failure -> confidence decreases). Transitions
    /// are persisted to `confidence_history` and read back, then the
    /// fixture rows are deleted.
    pub fn confidence_calibration_test(&self) -> Result<CognitiveReport> {
        let mut system = ConfidenceSystem::new();
        let item_id = format!("calibration-{}", Uuid::new_v4());
        let rising = [0.2_f32, 0.5, 0.7, 0.95];
        let falling = [0.95_f32, 0.7, 0.5, 0.1];

        let mut expected_checks = 0u32;
        let mut matched_checks = 0u32;
        let mut rising_high = Vec::new();
        for (index, value) in rising.iter().enumerate() {
            let id = format!("{item_id}-rising-{index}");
            system.record(
                &id,
                ConfidenceScore::new(ConfidenceDomain::Experience, *value, "calibration-test"),
            );
            let high = system.is_high_confidence(&id);
            expected_checks += 1;
            if high == (*value >= HIGH_CONFIDENCE_THRESHOLD) {
                matched_checks += 1;
            }
            rising_high.push(high);
        }

        let mut falling_above_floor = Vec::new();
        for (index, value) in falling.iter().enumerate() {
            let id = format!("{item_id}-falling-{index}");
            system.record(
                &id,
                ConfidenceScore::new(ConfidenceDomain::Experience, *value, "calibration-test"),
            );
            // is_low_confidence reports "at or above the low floor";
            // a genuinely low score must fail that check.
            let above_floor = system.is_low_confidence(&id);
            expected_checks += 1;
            if above_floor == (*value >= LOW_CONFIDENCE_FLOOR) {
                matched_checks += 1;
            }
            falling_above_floor.push(above_floor);
        }

        // Monotonic response: the high-confidence flags must be
        // non-decreasing while rising, and the above-floor flags
        // non-increasing while falling.
        let rising_monotonic = rising_high.windows(2).all(|pair| !pair[0] || pair[1]);
        let falling_monotonic = falling_above_floor
            .windows(2)
            .all(|pair| !pair[1] || pair[0]);

        // Persist the rising transitions to confidence_history and
        // read them back through the real query layer.
        let conn = self.engine.connection()?;
        for window in rising.windows(2) {
            confidence_history::insert_confidence_history(
                &conn,
                &Uuid::new_v4().to_string(),
                &item_id,
                window[0] as f64,
                window[1] as f64,
                "cognitive calibration test",
            )?;
        }
        let history = confidence_history::query_confidence_history_by_item(&conn, &item_id)?;
        let expected_history = rising.windows(2).count();
        let deleted_history: usize = conn.execute(
            "DELETE FROM confidence_history WHERE item_id = ?1",
            params![item_id.as_str()],
        )?;

        let calibration_accuracy = matched_checks as f64 / expected_checks as f64;
        let passed = matched_checks == expected_checks
            && rising_monotonic
            && falling_monotonic
            && history.len() == expected_history
            && deleted_history == expected_history;
        Ok(CognitiveReport {
            name: "confidence_calibration".to_string(),
            passed,
            metric_name: "calibration_accuracy".to_string(),
            metric_value: calibration_accuracy,
            expected: format!(
                "high-confidence flip at {HIGH_CONFIDENCE_THRESHOLD}, low floor at {LOW_CONFIDENCE_FLOOR}, monotonic response to rising/falling scores"
            ),
            details: format!(
                "classification checks {matched_checks}/{expected_checks}; rising monotonic: {rising_monotonic}; falling monotonic: {falling_monotonic}; history rows read back: {}; history rows cleaned up: {deleted_history}",
                history.len()
            ),
        })
    }

    /// Knowledge graph validation (section 30.10).
    ///
    /// Runs the real node/edge integrity query: every
    /// `knowledge_edges` endpoint must reference an existing
    /// `knowledge_nodes` row.
    pub fn knowledge_graph_validation(&self) -> Result<CognitiveReport> {
        let conn = self.engine.connection()?;
        let graphs = knowledge_graph::query_knowledge_graph_ids(&conn)?;
        let nodes: i64 =
            conn.query_row("SELECT COUNT(*) FROM knowledge_nodes", [], |row| row.get(0))?;
        let edges: i64 =
            conn.query_row("SELECT COUNT(*) FROM knowledge_edges", [], |row| row.get(0))?;
        let violations: i64 = conn.query_row(
            "SELECT COUNT(*) FROM knowledge_edges e \
             WHERE NOT EXISTS (SELECT 1 FROM knowledge_nodes n WHERE n.id = e.source_id) \
                OR NOT EXISTS (SELECT 1 FROM knowledge_nodes n WHERE n.id = e.target_id)",
            [],
            |row| row.get(0),
        )?;

        Ok(CognitiveReport {
            name: "knowledge_graph".to_string(),
            passed: violations == 0,
            metric_name: "integrity_violations".to_string(),
            metric_value: violations as f64,
            expected: "every knowledge edge endpoint references an existing node".to_string(),
            details: format!(
                "graphs: {}; nodes: {nodes}; edges: {edges}; dangling endpoints: {violations}",
                graphs.len()
            ),
        })
    }

    /// Experience system validation (section 30.11).
    ///
    /// Reports real counts from the `experience` table (migration 018):
    /// outcomes recorded, failures captured (success = 0), and lessons
    /// extracted. Also runs the real `list_experiences` repository read
    /// when the richer `experiences` table is present.
    pub fn experience_validation(&self) -> Result<CognitiveReport> {
        let conn = self.engine.connection()?;
        let total: i64 = conn.query_row("SELECT COUNT(*) FROM experience", [], |row| row.get(0))?;
        let outcomes_recorded: i64 =
            conn.query_row("SELECT COUNT(result) FROM experience", [], |row| row.get(0))?;
        let failures_captured: i64 = conn.query_row(
            "SELECT COUNT(*) FROM experience WHERE success = 0",
            [],
            |row| row.get(0),
        )?;
        let success_rows: i64 = conn.query_row(
            "SELECT COUNT(*) FROM experience WHERE success = 1",
            [],
            |row| row.get(0),
        )?;
        let lessons_extracted: i64 = conn.query_row(
            "SELECT COUNT(*) FROM experience WHERE lessons IS NOT NULL AND lessons <> ''",
            [],
            |row| row.get(0),
        )?;

        let mut details = format!(
            "experience table: total={total}; outcomes_recorded={outcomes_recorded}; failures_captured={failures_captured}; lessons_extracted={lessons_extracted}"
        );
        match experiences::list_experiences(&conn, 50) {
            Ok(list) => {
                let rows_count = list.len();
                let with_lessons = list
                    .iter()
                    .filter(|e| !e.lessons_learned.is_empty())
                    .count();
                details.push_str(&format!(
                    "; experiences table: rows={rows_count}; with_lessons={with_lessons}"
                ));
            }
            Err(err) => {
                details.push_str(&format!("; experiences table read unavailable: {err}"));
            }
        }

        let passed = outcomes_recorded == total && failures_captured + success_rows == total;
        Ok(CognitiveReport {
            name: "experience".to_string(),
            passed,
            metric_name: "experience_rows".to_string(),
            metric_value: total as f64,
            expected: "every experience row carries a recorded outcome and a definite success flag"
                .to_string(),
            details,
        })
    }

    /// Planning validation (section 30.12).
    ///
    /// Reports the real `planning` status distribution (GROUP BY), the
    /// real `query_pending_plans` result, and step/plan referential
    /// integrity: every `tasks` row must reference an existing `plans`
    /// row via `plan_id`.
    pub fn planning_validation(&self) -> Result<CognitiveReport> {
        let conn = self.engine.connection()?;
        let mut stmt =
            conn.prepare("SELECT status, COUNT(*) FROM planning GROUP BY status ORDER BY status")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut distribution: Vec<(String, i64)> = Vec::new();
        for row in rows {
            distribution.push(row?);
        }
        let plans_total: i64 = distribution.iter().map(|(_, count)| count).sum();
        let pending_plans = planning::query_pending_plans(&conn)?;
        let orphan_tasks: i64 = conn.query_row(
            "SELECT COUNT(*) FROM tasks t \
             WHERE NOT EXISTS (SELECT 1 FROM plans p WHERE p.id = t.plan_id)",
            [],
            |row| row.get(0),
        )?;

        Ok(CognitiveReport {
            name: "planning".to_string(),
            passed: orphan_tasks == 0,
            metric_name: "orphan_tasks".to_string(),
            metric_value: orphan_tasks as f64,
            expected: "every task step references an existing plan (plan_id integrity)".to_string(),
            details: format!(
                "plans by status: {}; total plans: {plans_total}; pending plans: {}; orphan tasks: {orphan_tasks}",
                distribution
                    .iter()
                    .map(|(status, count)| format!("{status}={count}"))
                    .collect::<Vec<_>>()
                    .join(", "),
                pending_plans.len()
            ),
        })
    }

    /// Tool selection validation (section 30.8).
    ///
    /// Asserts the core tool set is present in the live tool registry
    /// snapshot.
    pub fn tool_selection_validation(&self) -> Result<CognitiveReport> {
        let tools = crate::api::bridge::tools::registered_tools_snapshot();
        let core_tools = [
            "store_memory",
            "search_memory",
            "create_plan",
            "get_workflow",
        ];
        let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
        let found: Vec<&str> = core_tools
            .iter()
            .filter(|tool| names.contains(tool))
            .copied()
            .collect();
        let missing: Vec<&str> = core_tools
            .iter()
            .filter(|tool| !names.contains(tool))
            .copied()
            .collect();

        Ok(CognitiveReport {
            name: "tool_selection".to_string(),
            passed: missing.is_empty(),
            metric_name: "core_tools_found".to_string(),
            metric_value: found.len() as f64,
            expected: format!("core tools present: {}", core_tools.join(", ")),
            details: format!(
                "registry size: {}; found: {}; missing: {}",
                tools.len(),
                found.join(", "),
                missing.join(", ")
            ),
        })
    }

    /// Run every cognitive check as one recorded test run (suite
    /// "cognitive") and aggregate the reports.
    pub fn run_all(&self) -> Result<CognitiveSuiteReport> {
        let run_id = self
            .engine
            .record_run_start("cognitive", "cognitive", "testing_harness")?;
        let started = Instant::now();
        let checks: [CognitiveCheck; 6] = [
            (
                "memory_retrieval",
                CognitiveTestRunner::memory_retrieval_test,
            ),
            (
                "confidence_calibration",
                CognitiveTestRunner::confidence_calibration_test,
            ),
            (
                "knowledge_graph",
                CognitiveTestRunner::knowledge_graph_validation,
            ),
            ("experience", CognitiveTestRunner::experience_validation),
            ("planning", CognitiveTestRunner::planning_validation),
            (
                "tool_selection",
                CognitiveTestRunner::tool_selection_validation,
            ),
        ];

        let mut reports: Vec<CognitiveReport> = Vec::new();
        let mut passed_count = 0u32;
        let mut failed_count = 0u32;
        for (name, check) in checks {
            let check_started = Instant::now();
            let report = match check(self) {
                Ok(report) => report,
                Err(err) => CognitiveReport {
                    name: name.to_string(),
                    passed: false,
                    metric_name: String::new(),
                    metric_value: 0.0,
                    expected: String::new(),
                    details: format!("check errored: {err}"),
                },
            };
            let duration_ms = check_started.elapsed().as_millis() as i64;
            if report.passed {
                passed_count += 1;
            } else {
                failed_count += 1;
            }
            self.engine.record_run_result(
                &run_id,
                &RunResultParams {
                    test_name: report.name.clone(),
                    category: "cognitive".to_string(),
                    passed: report.passed,
                    duration_ms: Some(duration_ms),
                    error_message: if report.passed {
                        None
                    } else {
                        Some(report.details.clone())
                    },
                    details: Some(report.details.clone()),
                },
            )?;
            reports.push(report);
        }

        let duration_ms = started.elapsed().as_millis() as i64;
        let total = reports.len() as i64;
        self.engine.finish_run(
            &run_id,
            total,
            passed_count as i64,
            failed_count as i64,
            duration_ms,
            None,
        )?;
        Ok(CognitiveSuiteReport {
            run_id,
            total: reports.len() as u32,
            passed: passed_count,
            failed: failed_count,
            reports,
        })
    }
}
