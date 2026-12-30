// src/experience/layout.rs
//! Shared parser for the experience memory layout.
//!
//! Experiences are stored in the `memories` table as a three-line text
//! layout (produced by `MemoryCard::from_experience`):
//!   line 1: "Experience: {title}"
//!   line 2: {description}
//!   line 3: "(outcome: ..., type: ..., committed: ..., archived: ..., evidence_count: ...)"
//!
//! This module is the single source of truth for reading and writing that
//! layout, so the database layer, the repository and the MCP tool layer all
//! agree on the same bytes (Architecture §5.7 contract fields).

use serde::{Deserialize, Serialize};

/// The parsed fields of an experience stored in the memory table.
///
/// Mirrors the contract fields an experience carries through storage
/// (Architecture §5.7). Fields not covered by the layout (observations,
/// lessons, tags, metadata, ...) are not recovered by a round-trip and are
/// re-defaulted by the reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExperienceLayout {
    /// Experience title (line 1, after the "Experience: " prefix).
    pub title: String,
    /// Free-text description (line 2).
    pub description: String,
    /// Outcome label, stored verbatim (free-form outcome message or kind).
    pub outcome: String,
    /// Experience type in the tool vocabulary (snake_case).
    pub experience_type: String,
    /// Whether the experience has been committed (immutable after this).
    pub committed: bool,
    /// Whether the experience has been archived (soft-delete).
    pub archived: bool,
    /// Number of evidence items attached at storage time.
    pub evidence_count: usize,
}

/// Read one field from the line-3 metadata section.
///
/// Mirrors the historical `parse_experience_memory` semantics: split on the
/// field key (including its trailing space), take the segment after it, and
/// stop at the first comma so the next field does not leak in.
fn metadata_field(metadata: &str, key: &str) -> String {
    metadata
        .split(&format!("{key}: "))
        .nth(1)
        .and_then(|rest| rest.split(',').next())
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Parse the experience layout from stored memory content.
///
/// Returns `None` when the content does not start with "Experience: ".
/// Missing metadata fields fall back to empty / false / zero values so a
/// partially formatted card still yields usable data.
pub fn parse_experience_layout(content: &str) -> Option<ExperienceLayout> {
    if !content.starts_with("Experience: ") {
        return None;
    }

    let mut lines = content.lines();
    let first = lines.next().unwrap_or_default();
    let title = first
        .strip_prefix("Experience: ")
        .unwrap_or(first)
        .to_string();
    let description = lines.next().unwrap_or_default().to_string();
    let metadata = lines.next().unwrap_or_default();

    let outcome = metadata_field(metadata, "outcome");
    // The stored type may be the Rust enum name ("ToolExecution"); the tool
    // vocabulary is snake_case ("tool_execution").
    let experience_type = experience_type_to_snake_case(&metadata_field(metadata, "type"));
    let committed = metadata_field(metadata, "committed") == "true";
    let archived = metadata_field(metadata, "archived") == "true";
    let evidence_count = metadata
        .split("evidence_count: ")
        .nth(1)
        .and_then(|rest| rest.split([',', ')']).next())
        .and_then(|token| token.trim().parse::<u32>().ok())
        .unwrap_or(0) as usize;

    Some(ExperienceLayout {
        title,
        description,
        outcome,
        experience_type,
        committed,
        archived,
        evidence_count,
    })
}

/// Produce the stored content for an experience.
///
/// Exact inverse of [`parse_experience_layout`]: emits the canonical
/// three-line layout, byte-identical to what `MemoryCard::from_experience`
/// has always written.
pub fn experience_layout_content(
    title: &str,
    description: &str,
    outcome: &str,
    experience_type: &str,
    committed: bool,
    archived: bool,
    evidence_count: usize,
) -> String {
    format!(
        "Experience: {title}\n{description}\n(outcome: {outcome}, type: {experience_type}, committed: {committed}, archived: {archived}, evidence_count: {evidence_count})"
    )
}

/// Convert a Rust enum variant name to the snake_case spelling used by the
/// tool vocabulary ("ToolExecution" -> "tool_execution").
///
/// Already snake_case input (the Display spelling of `ExperienceType`)
/// passes through unchanged.
pub fn experience_type_to_snake_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (index, ch) in name.chars().enumerate() {
        if ch.is_uppercase() {
            if index > 0 {
                out.push('_');
            }
            out.extend(ch.to_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}
