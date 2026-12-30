//! Architecture Validation — Unit testing, integration testing, architecture
//! validation, cognitive evaluation, regression testing, benchmarks (Chapter 30).
//!
//! Per Architecture §30.1-30.6:
//! - Unit testing: individual subsystem tests (§30.4)
//! - Integration testing: cross-subsystem interaction tests (§30.5)
//! - Architecture validation: verify architecture alignment (§30.6)
//!
//! The validator performs REAL checks against the live database schema:
//!
//! - the schema version (read from `schema_version`) must be at or
//!   above the current migration head (32);
//! - each chapter maps to the required tables its storage layer
//!   persists (see [`CHAPTER_REQUIRED_TABLES`]); every table is
//!   checked for existence in `sqlite_master`. Present ->
//!   [`ValidationStatus::Aligned`], missing ->
//!   [`ValidationStatus::MissingComponent`].

use anyhow::Result;
use rusqlite::{Connection, params};

/// Architecture validation result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationStatus {
    /// Architecture aligns with spec.
    Aligned,
    /// Architecture has minor deviation.
    MinorDeviation,
    /// Architecture has major deviation.
    MajorDeviation,
    /// Architecture is missing required component.
    MissingComponent,
}

impl ValidationStatus {
    /// Return status label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Aligned => "Aligned",
            Self::MinorDeviation => "MinorDeviation",
            Self::MajorDeviation => "MajorDeviation",
            Self::MissingComponent => "MissingComponent",
        }
    }
}

/// A validation check for architecture alignment.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchitectureCheck {
    /// Component checked.
    pub component: String,
    /// Status.
    pub status: ValidationStatus,
    /// Details.
    pub details: String,
    /// Timestamp.
    pub timestamp: i64,
}

impl ArchitectureCheck {
    /// Create a new check.
    pub fn new(component: &str, status: ValidationStatus, details: &str) -> Self {
        Self {
            component: component.to_string(),
            status,
            details: details.to_string(),
            timestamp: chrono::Utc::now().timestamp(),
        }
    }
}

/// Architecture validation manager.
#[derive(Debug, Clone, Default)]
pub struct ArchitectureValidator {
    /// Validation checks performed.
    checks: Vec<ArchitectureCheck>,
    /// Overall alignment status.
    overall_aligned: bool,
}

impl ArchitectureValidator {
    /// Create a new validator.
    pub fn new() -> Self {
        Self {
            checks: Vec::new(),
            overall_aligned: true,
        }
    }

    /// Add a validation check.
    pub fn add_check(&mut self, check: ArchitectureCheck) {
        if check.status == ValidationStatus::MajorDeviation
            || check.status == ValidationStatus::MissingComponent
        {
            self.overall_aligned = false;
        }
        self.checks.push(check);
    }

    /// Check if architecture is fully aligned.
    pub fn is_aligned(&self) -> bool {
        self.overall_aligned
            && !self
                .checks
                .iter()
                .any(|c| c.status == ValidationStatus::MissingComponent)
    }

    /// Get all checks.
    pub fn get_checks(&self) -> Vec<ArchitectureCheck> {
        self.checks.clone()
    }

    /// Get missing components.
    pub fn get_missing_components(&self) -> Vec<String> {
        self.checks
            .iter()
            .filter(|c| c.status == ValidationStatus::MissingComponent)
            .map(|c| c.component.clone())
            .collect()
    }

    /// Get major deviations.
    pub fn get_major_deviations(&self) -> Vec<String> {
        self.checks
            .iter()
            .filter(|c| c.status == ValidationStatus::MajorDeviation)
            .map(|c| c.component.clone())
            .collect()
    }
}

/// Minimum schema version: the current migration head.
const MIN_SCHEMA_VERSION: i32 = 32;

/// Chapter -> required tables map. Each entry lists the real SQLite
/// table names the chapter's storage layer persists.
const CHAPTER_REQUIRED_TABLES: &[(&str, &[&str])] = &[
    ("Chapter 05 - Data Contracts", &["data_contracts"]),
    ("Chapter 06 - Conversation Engine", &["conversation"]),
    ("Chapter 08 - Memory Engine", &["memories"]),
    ("Chapter 09 - Experience Engine", &["experience"]),
    ("Chapter 11 - Planning Engine", &["planning"]),
    ("Chapter 12 - Execution Engine", &["execution"]),
    ("Chapter 13 - Tool Engine", &["tool"]),
    (
        "Chapter 17 - Knowledge",
        &["learned_knowledge", "knowledge_nodes", "knowledge_edges"],
    ),
    ("Chapter 19 - Confidence System", &["confidence_history"]),
    (
        "Chapter 21 - Storage Architecture",
        &["ai_model", "storage_audits"],
    ),
    ("Chapter 22 - Database Design", &["architecture_trace"]),
    ("Chapter 23 - Background Workers", &["scheduled_tasks"]),
    (
        "Chapter 25 - Security and Trust",
        &["security_audits", "capability_grants"],
    ),
    ("Chapter 27 - Observability", &["diagnostics"]),
    (
        "Chapter 30 - Testing",
        &[
            "test_runs",
            "test_results",
            "benchmarks",
            "failures",
            "experiments",
            "regressions",
        ],
    ),
];

/// Validate architecture against the v0.0.2 specification using the
/// live database connection.
/// Per Architecture §30.6 (Architecture Validation): checks are real
/// schema queries, not hardcoded claims.
pub fn validate_architecture(conn: &Connection) -> ArchitectureValidator {
    let mut validator = ArchitectureValidator::new();

    // Schema version gate: the current migration head is 32.
    match conn.query_row(
        "SELECT version FROM schema_version ORDER BY version DESC LIMIT 1",
        [],
        |row| row.get::<_, i32>(0),
    ) {
        Ok(version) if version >= MIN_SCHEMA_VERSION => {
            validator.add_check(ArchitectureCheck::new(
                "Chapter 22 - Database Schema Version",
                ValidationStatus::Aligned,
                &format!("schema version {version} >= {MIN_SCHEMA_VERSION}"),
            ))
        }
        Ok(version) => validator.add_check(ArchitectureCheck::new(
            "Chapter 22 - Database Schema Version",
            ValidationStatus::MajorDeviation,
            &format!("schema version {version} is below the required {MIN_SCHEMA_VERSION}"),
        )),
        Err(err) => validator.add_check(ArchitectureCheck::new(
            "Chapter 22 - Database Schema Version",
            ValidationStatus::MajorDeviation,
            &format!("schema_version unreadable: {err}"),
        )),
    }

    // Chapter-by-chapter required table checks against sqlite_master.
    for (chapter, required_tables) in CHAPTER_REQUIRED_TABLES {
        let mut present: Vec<&str> = Vec::new();
        let mut missing: Vec<String> = Vec::new();
        let mut query_error: Option<String> = None;
        for table in *required_tables {
            match table_exists(conn, table) {
                Ok(true) => present.push(table),
                Ok(false) => missing.push((*table).to_string()),
                Err(err) => {
                    missing.push((*table).to_string());
                    if query_error.is_none() {
                        query_error = Some(err.to_string());
                    }
                }
            }
        }
        let (status, details) = if missing.is_empty() {
            (
                ValidationStatus::Aligned,
                format!("required tables present: {}", present.join(", ")),
            )
        } else if let Some(reason) = &query_error {
            (
                ValidationStatus::MissingComponent,
                format!(
                    "missing or unreadable tables: {}; query error: {reason}",
                    missing.join(", ")
                ),
            )
        } else {
            (
                ValidationStatus::MissingComponent,
                format!("missing tables: {}", missing.join(", ")),
            )
        };
        validator.add_check(ArchitectureCheck::new(chapter, status, &details));
    }

    validator
}

/// Check whether a table exists in `sqlite_master`.
fn table_exists(conn: &Connection, table: &str) -> Result<bool> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        params![table],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}
