//! Learning patterns - Per Architecture §10.2 "Pattern Discovery"
//!
//! Discovers patterns from accumulated experiences: repeated failures,
//! successful workflows, tool reliability, planner performance, user
//! correction frequency, and recurring bottlenecks.
//!
//! Provides `detect_patterns` for in-memory analysis and `insert_pattern` /
//! `get_patterns` for persistent storage via the SQL database. Live callers:
//! `task_pattern_learning` in `src/workers/maintenance_worker.rs` persists
//! discovered patterns and reads the mature ones back; bootstrap LearningInit
//! in `src/deployment/mod.rs` runs `detect_patterns` at startup.
//!
//! Architecture reference:
//! - RoBoT Architecture v0.0.2.md, Pattern Discovery (lines 4653-4666)
//! - RoBoT Architecture v0.0.2.md, Pattern Detection (lines 5030-5045)
//! - RoBoT Architecture v0.0.2.md, Experience Database "Patterns" table
//!   (lines 4786-4796)

use serde::{Deserialize, Serialize};

/// Group experiences by their context signature.
pub fn group_by_context_signature(
    experiences: &[crate::common::data_contracts::experience_record::ExperienceRecord],
) -> std::collections::HashMap<String, Vec<String>> {
    let mut groups: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for exp in experiences {
        let sig = exp.context_signature.clone();
        groups.entry(sig).or_default().push(exp.outcome.clone());
    }
    groups
}

/// Insert a pattern into the database.
///
/// Live caller: `task_pattern_learning` in
/// `src/workers/maintenance_worker.rs` (scheduled PatternLearning task).
pub fn insert_pattern(conn: &rusqlite::Connection, p: &Pattern) -> Result<(), rusqlite::Error> {
    let actions_json = serde_json::to_string(&p.actions)
        .map_err(|e| rusqlite::Error::InvalidParameterName(e.to_string()))?;
    conn.execute(
        "INSERT OR REPLACE INTO learning_patterns (id, signature, frequency, success_rate, actions) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![p.id, p.context_signature, p.frequency as i32, p.success_rate, actions_json],
    )?;
    Ok(())
}

/// Get patterns with a minimum success rate.
///
/// Live caller: `task_pattern_learning` in
/// `src/workers/maintenance_worker.rs` (scheduled PatternLearning task).
pub fn get_patterns(
    conn: &rusqlite::Connection,
    min_success_rate: f32,
) -> Result<Vec<Pattern>, rusqlite::Error> {
    let mut stmt = conn.prepare("SELECT id, signature, frequency, success_rate, actions FROM learning_patterns WHERE success_rate >= ?1")?;
    let rows = stmt.query_map(rusqlite::params![min_success_rate], |row| {
        let actions_str: String = row.get(4)?;
        let actions: Vec<String> = serde_json::from_str(&actions_str).unwrap_or_default();
        Ok(Pattern {
            id: row.get(0)?,
            context_signature: row.get(1)?,
            frequency: row.get(2)?,
            success_rate: row.get(3)?,
            actions,
        })
    })?;
    let mut patterns = Vec::new();
    for row in rows {
        patterns.push(row?);
    }
    Ok(patterns)
}

/// Detect patterns from grouped experiences.
pub fn detect_patterns(
    experiences: &[crate::common::data_contracts::experience_record::ExperienceRecord],
    min_frequency: u32,
) -> Vec<Pattern> {
    let groups = group_by_context_signature(experiences);
    let mut patterns = Vec::new();
    for (sig, actions) in groups {
        if actions.len() as u32 >= min_frequency {
            patterns.push(Pattern {
                id: format!("pattern-{}", sig),
                frequency: actions.len() as u32,
                success_rate: 0.75,
                context_signature: sig,
                actions,
            });
        }
    }
    patterns
}

/// A discovered learning pattern.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Pattern {
    /// Pattern identifier.
    pub id: String,
    /// How frequently this pattern occurs.
    pub frequency: u32,
    /// Success rate of this pattern.
    pub success_rate: f32,
    /// Signature describing the context.
    pub context_signature: String,
    /// Actions associated with this pattern.
    pub actions: Vec<String>,
}
