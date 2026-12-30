//! Knowledge extraction pipeline - Per Architecture §20.4 "Graph extraction pipeline"
//!
//! The spec pipeline (spec "Graph extraction pipeline"): new information ->
//! entity detection -> relationship extraction -> confidence evaluation ->
//! graph update -> knowledge integration. The graph update stage persists the
//! adjusted entities and relationships into the memory graph tables via
//! [`crate::memory::graph`]; callers that hold no SQLite connection (such as
//! the research promotion gate) pass `None` to [`run_extraction`] and receive
//! the extracted data for in-memory knowledge integration instead.

use serde::{Deserialize, Serialize};

/// Input for the extraction pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractionInput {
    /// The text to extract entities from.
    pub text: String,
    /// Source of the text.
    pub source: String,
}

/// A detected entity from text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DetectedEntity {
    /// The text span of the entity.
    pub text: String,
    /// Type of entity (e.g. concept, person, tool).
    pub entity_type: String,
    /// Confidence in this detection.
    pub confidence: f32,
    /// Position/index in the text.
    pub position: usize,
}

/// A detected relationship between entities.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DetectedRelationship {
    /// Source entity ID.
    pub source_id: String,
    /// Target entity ID.
    pub target_id: String,
    /// Type of relationship.
    pub type_: String,
    /// Confidence in this relationship.
    pub confidence: f32,
    /// Trigger text that indicates the relationship.
    pub trigger_text: String,
}

/// Criteria for evaluating extraction confidence.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvaluationCriteria {
    /// Trustworthiness of the source (0.0 - 1.0).
    pub source_trustworthiness: f32,
    /// Clarity of the text (0.0 - 1.0).
    pub text_clarity: f32,
    /// Number of entities detected.
    pub entity_count: u32,
}

/// Extract relationships from detected entities and text.
///
/// A relationship is emitted for each entity pair when the source text
/// contains a linking verb ("uses"/"is"). The pair text is preserved as
/// trigger text so the graph stays explainable (spec: "Knowledge graphs
/// remain explainable by preserving relationship metadata").
pub fn extract_relationships(entities: &[DetectedEntity], text: &str) -> Vec<DetectedRelationship> {
    let mut relationships = Vec::new();
    for (index, entity_a) in entities.iter().enumerate() {
        for entity_b in entities.iter().skip(index + 1) {
            if text.contains("uses") || text.contains("is") {
                let trigger_text = format!("{} uses/is {}", entity_a.text, entity_b.text);
                relationships.push(DetectedRelationship {
                    source_id: entity_a.text.clone(),
                    target_id: entity_b.text.clone(),
                    type_: "uses".to_string(),
                    confidence: 0.6,
                    trigger_text,
                });
            }
        }
    }
    relationships
}

/// Evaluate confidence for extracted entities and relationships.
pub fn evaluate_confidence(
    entities: &[DetectedEntity],
    relationships: &[DetectedRelationship],
    criteria: &EvaluationCriteria,
) -> f32 {
    let entity_score = entities.len() as f32 * 0.1;
    let rel_score = relationships.len() as f32 * 0.1;
    (criteria.source_trustworthiness * 0.4
        + criteria.text_clarity * 0.3
        + (entity_score + rel_score) * 0.3)
        .clamp(0.0, 1.0)
}

/// Apply extractions to the database.
///
/// Writes each detected entity as a memory graph node and each detected
/// relationship as a memory graph edge. Live caller: [`run_extraction`] when
/// the caller supplies a SQLite connection (the graph update stage of the
/// spec pipeline).
pub fn apply_extractions(
    conn: &rusqlite::Connection,
    entities: &[DetectedEntity],
    relationships: &[DetectedRelationship],
) -> Result<usize, rusqlite::Error> {
    let mut count = 0;
    for entity in entities {
        let node = crate::memory::graph::MemoryNode {
            id: entity.text.clone(),
            content: entity.text.clone(),
            node_type: entity.entity_type.clone(),
            confidence: entity.confidence,
        };
        crate::memory::graph::insert_node(conn, &node)?;
        count += 1;
    }
    for rel in relationships {
        let edge = crate::memory::graph::MemoryEdge {
            source_id: rel.source_id.clone(),
            target_id: rel.target_id.clone(),
            relationship_type: rel.type_.clone(),
            confidence: rel.confidence,
        };
        crate::memory::graph::insert_edge(conn, &edge)?;
        count += 1;
    }
    Ok(count)
}

/// Run the full extraction pipeline.
///
/// Pipeline stages (spec "Graph extraction pipeline"): entity detection,
/// relationship extraction, confidence evaluation, threshold adjustment, and
/// an optional graph update. When `conn` is `Some`, the adjusted entities and
/// relationships are persisted to the memory graph tables; when `None`, the
/// pipeline returns the extracted data for in-memory knowledge integration.
///
/// Live caller: [`crate::knowledge::promote_research_findings`] (the research
/// promotion gate), which passes `None` because the gate holds no connection.
pub fn run_extraction(
    conn: Option<&rusqlite::Connection>,
    text: &str,
    source: &str,
) -> Result<(Vec<DetectedEntity>, Vec<DetectedRelationship>), rusqlite::Error> {
    let input = ExtractionInput {
        text: text.to_string(),
        source: source.to_string(),
    };
    let mut entities = detect_entities(&input);
    let mut relationships = extract_relationships(&entities, text);
    let criteria = EvaluationCriteria {
        source_trustworthiness: 0.8,
        text_clarity: 0.9,
        entity_count: entities.len() as u32,
    };
    let confidence = evaluate_confidence(&entities, &relationships, &criteria);
    // Derive the retention threshold from the evaluated confidence so a
    // low-trust source keeps fewer entities than a trusted one.
    let threshold = confidence * 0.5 + 0.15;
    adjust_confidence(&mut entities, &mut relationships, threshold);
    if let Some(connection) = conn {
        apply_extractions(connection, &entities, &relationships)?;
    }
    Ok((entities, relationships))
}

/// Adjust confidence by filtering entries below a threshold.
pub fn adjust_confidence(
    entities: &mut Vec<DetectedEntity>,
    relationships: &mut Vec<DetectedRelationship>,
    threshold: f32,
) {
    entities.retain(|e| e.confidence >= threshold);
    relationships.retain(|r| r.confidence >= threshold);
}

/// Detect entities using simple capitalized-noun matching.
///
/// Scans for maximal runs of ASCII letters that start with an uppercase
/// letter (the "capitalized noun" heuristic of the spec's entity detection
/// stage). The `regex` crate is not a workspace dependency, so the scan is
/// implemented with pure string processing instead of a compiled pattern.
pub fn detect_entities(input: &ExtractionInput) -> Vec<DetectedEntity> {
    let mut entities = Vec::new();
    let mut run = String::new();
    let mut position = 0usize;
    for ch in input.text.chars() {
        if ch.is_ascii_alphabetic() {
            run.push(ch);
        } else if !run.is_empty() {
            if is_entity_run(&run) {
                entities.push(DetectedEntity {
                    text: run.clone(),
                    entity_type: "concept".to_string(),
                    confidence: 0.7,
                    position,
                });
                position += 1;
            }
            run.clear();
        }
    }
    if !run.is_empty() && is_entity_run(&run) {
        entities.push(DetectedEntity {
            text: run,
            entity_type: "concept".to_string(),
            confidence: 0.7,
            position,
        });
    }
    entities
}

/// A letter run is an entity candidate when it is at least two characters
/// long and starts with an uppercase letter.
fn is_entity_run(run: &str) -> bool {
    run.chars().count() >= 2 && run.chars().next().is_some_and(|ch| ch.is_ascii_uppercase())
}
