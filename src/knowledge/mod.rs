// src/knowledge/mod.rs
//! Knowledge System - Manages information that has gained sufficient confidence
//! to influence reasoning.
//!
//! Per architecture #2.3:
//! - Maintain trusted information
//! - Track confidence
//! - Store relationships
//! - Manage knowledge evolution
//! - Connect concepts together
//!
//! Knowledge is not static - it changes as new evidence appears.

use crate::experience::ResearchOutcome;
use crate::research::Finding;
use std::collections::HashMap;

pub mod extraction;
pub mod graph;
pub mod graph_verification;
pub mod query;
pub mod resolution;
pub mod store;
pub mod types;
pub mod world_model;

pub use query::{KnowledgeQuery, KnowledgeResult, apply_query, rank_items};
pub use store::KnowledgeStore;
pub use types::KnowledgeItem;

/// Wire graph verification contracts.
/// Promote research findings to the knowledge store.
/// Gate (research_engine.md Rule 8, L216): outcome = solved AND
/// confidence >= 0.7. The outcome gate is enforced here rather than by
/// callers, so no call site can promote findings from a failed or partial
/// research run. Each promoted Finding becomes a KnowledgeItem tagged
/// "web", "research" and its source provider (research_engine.md L368),
/// with source="research:<url>".
pub async fn promote_research_findings(
    store: &KnowledgeStore,
    findings: &[Finding],
    query: &str,
    outcome: ResearchOutcome,
) -> usize {
    let mut promoted = 0usize;
    let mut blocked = 0usize;
    for finding in findings {
        if outcome == ResearchOutcome::Solved && finding.confidence >= 0.7 {
            let provider_tag = source_provider_tag(&finding.source_url);
            // Graph extraction pipeline (spec "Graph extraction pipeline":
            // entity detection -> relationship extraction -> confidence
            // evaluation). The promotion gate holds no SQLite connection, so
            // the optional graph sink is None here; the extracted entities are
            // integrated in memory as knowledge tags below.
            let extraction_source = format!("research:{}", finding.source_url);
            let (entities, relationships) =
                match extraction::run_extraction(None, &finding.statement, &extraction_source) {
                    Ok(extracted) => extracted,
                    Err(err) => {
                        tracing::warn!(
                            error = %err,
                            "Knowledge extraction failed; promoting statement without entities"
                        );
                        (Vec::new(), Vec::new())
                    }
                };
            // Entity resolution (spec "Entity resolution prevents duplicate
            // knowledge"): canonicalize each detected entity name and record
            // the alias variants observed for this finding.
            let mut alias_table: HashMap<String, String> = HashMap::new();
            for entity in &entities {
                let canonical = entity.text.to_lowercase();
                resolution::register_alias(&mut alias_table, &canonical, &entity.text);
            }
            let mut canonical_names: Vec<String> = Vec::new();
            for entity in &entities {
                if let Some(canonical) = resolution::resolve_entity(&entity.text, &alias_table)
                    && !canonical_names.contains(&canonical)
                {
                    canonical_names.push(canonical);
                }
            }
            let resolutions: Vec<resolution::EntityResolution> = canonical_names
                .iter()
                .map(|canonical_id| {
                    let aliases = entities
                        .iter()
                        .filter(|entity| entity.text.to_lowercase() == *canonical_id)
                        .map(|entity| entity.text.clone())
                        .collect();
                    resolution::EntityResolution {
                        canonical_id: canonical_id.clone(),
                        aliases,
                    }
                })
                .collect();
            let alias_count: usize = resolutions.iter().map(|entry| entry.aliases.len()).sum();
            tracing::info!(
                entities = entities.len(),
                relationships = relationships.len(),
                resolved_entities = resolutions.len(),
                aliases = alias_count,
                "Research finding extraction pipeline complete"
            );
            // Knowledge integration (spec pipeline final stage): the canonical
            // entity names become searchable tags on the promoted item.
            let mut tags = vec!["web".to_string(), "research".to_string(), provider_tag];
            tags.extend(resolutions.iter().map(|entry| entry.canonical_id.clone()));
            let item = KnowledgeItem::new(
                String::new(),
                types::KnowledgeType::Fact,
                finding.statement.clone(),
                finding.confidence,
                types::KnowledgeSource::External(format!("research:{}", finding.source_url)),
                tags,
            );
            let id = store.add(item);
            tracing::info!(
                knowledge_id = %id,
                confidence = finding.confidence,
                "Research finding promoted to knowledge"
            );
            promoted += 1;
        } else {
            blocked += 1;
        }
    }
    tracing::info!(
        findings_processed = findings.len(),
        promoted = promoted,
        blocked = blocked,
        query = query,
        outcome = %outcome,
        "Research promotion complete"
    );
    promoted
}

/// Derive the source-provider tag (research_engine.md L368) from a finding's
/// source URL: the URL host when one is present, "unknown" otherwise. The
/// Finding contract carries no provider field, so the host is the honest
/// provenance signal available at the knowledge gate.
fn source_provider_tag(source_url: &str) -> String {
    let trimmed = source_url.trim();
    if trimmed.is_empty() {
        return "unknown".to_string();
    }
    let after_scheme = match trimmed.find("://") {
        Some(idx) => &trimmed[idx + 3..],
        None => trimmed,
    };
    let host = after_scheme
        .split('/')
        .next()
        .unwrap_or_default()
        .split(['?', '#'])
        .next()
        .unwrap_or_default();
    if host.is_empty() {
        "unknown".to_string()
    } else {
        host.to_string()
    }
}
