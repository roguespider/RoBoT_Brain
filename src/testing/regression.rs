// src/testing/regression.rs
//! Regression detection between test runs (Chapter 30, section 30.17).
//!
//! Compares per-test outcomes between a baseline run and a current run
//! using the real `test_results` rows:
//!
//! - a test that passed in the baseline but failed in the current run
//!   is a "status" regression (severity "critical");
//! - a duration increase above 25% (when both runs recorded a
//!   non-null duration) is a "performance" regression (severity
//!   "warning").
//!
//! Every detected regression is recorded in the `regressions` table
//! via `validation::record_regression` (which computes `delta_pct`),
//! and the report is assembled from a real read-back of the recorded
//! rows.
//!
//! When `baseline_run_id` is `None`, the detector resolves the latest
//! earlier run of the same suite with a real query on `test_runs`
//! (newest `started_at` strictly before the current run's start). When
//! no such run exists, the report carries a `None` baseline and is
//! clean (there is nothing to compare against).

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::database::queries::validation;
use crate::database::queries::validation::RegressionRecord;
use crate::testing::ValidationEngine;

/// Duration increase (percent) beyond which a test is a performance
/// regression.
const PERFORMANCE_REGRESSION_THRESHOLD_PCT: f64 = 25.0;

/// Report of one regression comparison between two test runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegressionReport {
    /// Baseline run id (None when no earlier run of the same suite exists).
    pub baseline_run_id: Option<String>,
    /// Current run id.
    pub current_run_id: String,
    /// Regressions detected and recorded in this comparison.
    pub regressions: Vec<RegressionRecord>,
    /// True when no regression was detected.
    pub clean: bool,
}

/// Detects regressions between recorded test runs (section 30.17).
pub struct RegressionDetector {
    engine: Arc<ValidationEngine>,
}

impl RegressionDetector {
    /// Create a detector for the given engine.
    pub fn new(engine: Arc<ValidationEngine>) -> Self {
        Self { engine }
    }

    /// Compare `current_run_id` against `baseline_run_id`, or against
    /// the latest earlier run of the same suite when `baseline_run_id`
    /// is `None`. Detected regressions are recorded in the
    /// `regressions` table before the report is returned.
    pub fn detect(
        &self,
        baseline_run_id: Option<String>,
        current_run_id: String,
    ) -> Result<RegressionReport> {
        let conn = self.engine.connection()?;
        let current = validation::get_test_run(&conn, &current_run_id)?
            .ok_or_else(|| anyhow!("current test run {current_run_id} not found in test_runs"))?;

        let baseline_id = match &baseline_run_id {
            Some(id) => Some(id.clone()),
            None => Self::latest_earlier_run(&conn, &current)?,
        };
        let baseline_id_for_load = baseline_id.clone().unwrap_or_default();
        let baseline_results = Self::load_results(&conn, &baseline_id_for_load)?;
        let current_results = Self::load_results(&conn, &current_run_id)?;

        let mut new_ids: Vec<String> = Vec::new();
        for (test_name, (baseline_status, baseline_duration)) in &baseline_results {
            let Some((current_status, current_duration)) = current_results.get(test_name) else {
                // A test absent from the current run cannot be compared.
                continue;
            };

            // Status regression: passed in the baseline, failed now.
            if baseline_status == "passed" && current_status == "failed" {
                let regression_id = Uuid::new_v4().to_string();
                validation::record_regression(
                    &conn,
                    &validation::RegressionParams {
                        regression_id: regression_id.clone(),
                        baseline_run_id: baseline_id.clone(),
                        current_run_id: Some(current_run_id.clone()),
                        test_name: test_name.clone(),
                        metric: "status".to_string(),
                        baseline_value: Some(1.0),
                        current_value: Some(0.0),
                        severity: "critical".to_string(),
                    },
                )?;
                new_ids.push(regression_id);
            }

            // Performance regression: duration increased beyond the threshold.
            if let (Some(base_ms), Some(current_ms)) = (baseline_duration, current_duration)
                && *base_ms > 0
            {
                let delta_pct = (*current_ms as f64 - *base_ms as f64) / *base_ms as f64 * 100.0;
                if delta_pct > PERFORMANCE_REGRESSION_THRESHOLD_PCT {
                    let regression_id = Uuid::new_v4().to_string();
                    validation::record_regression(
                        &conn,
                        &validation::RegressionParams {
                            regression_id: regression_id.clone(),
                            baseline_run_id: baseline_id.clone(),
                            current_run_id: Some(current_run_id.clone()),
                            test_name: test_name.clone(),
                            metric: "duration_ms".to_string(),
                            baseline_value: Some(*base_ms as f64),
                            current_value: Some(*current_ms as f64),
                            severity: "warning".to_string(),
                        },
                    )?;
                    new_ids.push(regression_id);
                }
            }
        }

        // Read the recorded rows back so the report reflects what was
        // actually persisted (including the computed delta_pct).
        let recorded = validation::list_regressions(&conn, new_ids.len() as i64, false)?;
        let position: HashMap<&str, usize> = new_ids
            .iter()
            .enumerate()
            .map(|(index, id)| (id.as_str(), index))
            .collect();
        let mut ordered_pairs: Vec<(usize, RegressionRecord)> = recorded
            .into_iter()
            .filter_map(|record| {
                position
                    .get(record.id.as_str())
                    .map(|index| (*index, record))
            })
            .collect();
        ordered_pairs.sort_by_key(|(index, _)| *index);
        let regressions: Vec<RegressionRecord> = ordered_pairs
            .into_iter()
            .map(|(_, record)| record)
            .collect();
        let clean = regressions.is_empty();

        Ok(RegressionReport {
            baseline_run_id,
            current_run_id,
            regressions,
            clean,
        })
    }

    /// List unresolved regressions, newest first.
    pub fn list_unresolved(&self, limit: i64) -> Result<Vec<RegressionRecord>> {
        let conn = self.engine.connection()?;
        validation::list_regressions(&conn, limit, true)
    }

    /// Mark a regression as resolved.
    ///
    /// Performs the real `UPDATE regressions SET resolved = 1` and
    /// returns an error when no row matches the id.
    pub fn resolve(&self, regression_id: String) -> Result<()> {
        let conn = self.engine.connection()?;
        let updated = conn.execute(
            "UPDATE regressions SET resolved = 1 WHERE id = ?1",
            params![regression_id],
        )?;
        if updated == 0 {
            return Err(anyhow!(
                "cannot resolve regression: no row found with id {regression_id}"
            ));
        }
        Ok(())
    }

    /// Resolve the latest earlier run of the same suite (real query on
    /// `test_runs`, newest `started_at` strictly before the current
    /// run's start).
    fn latest_earlier_run(
        conn: &Connection,
        current: &validation::TestRunRecord,
    ) -> Result<Option<String>> {
        let mut stmt = conn.prepare(
            "SELECT id FROM test_runs \
             WHERE suite = ?1 AND id <> ?2 AND started_at < ?3 \
             ORDER BY started_at DESC, id DESC LIMIT 1",
        )?;
        let rows = stmt.query_map(
            params![current.suite, current.id, current.started_at],
            |row| row.get::<_, String>(0),
        )?;
        let mut found: Vec<String> = Vec::new();
        for row in rows {
            found.push(row?);
        }
        Ok(found.into_iter().next())
    }

    /// Load the per-test results of one run from `test_results`.
    ///
    /// When a test name appears multiple times within a run, the last
    /// recorded row wins (deterministic row order).
    fn load_results(
        conn: &Connection,
        run_id: &str,
    ) -> Result<HashMap<String, (String, Option<i64>)>> {
        let mut stmt = conn
            .prepare("SELECT test_name, status, duration_ms FROM test_results WHERE run_id = ?1")?;
        let rows = stmt.query_map(params![run_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<i64>>(2)?,
            ))
        })?;
        let mut results: HashMap<String, (String, Option<i64>)> = HashMap::new();
        for row in rows {
            let (test_name, status, duration_ms) = row?;
            results.insert(test_name, (status, duration_ms));
        }
        Ok(results)
    }
}
