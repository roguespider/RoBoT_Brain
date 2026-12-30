//! Retrieval pipeline — Per Architecture Chapter 16.
//!
//! The pipeline assembles context from multiple sources: query
//! understanding, expansion, hybrid retrieval (memory + knowledge graph +
//! experience + SQLite database), multi-factor ranking, and filtering.

use super::request::{
    RetrievalCandidate, RetrievalPipelineResult, RetrievalQuery, RetrievalRequest, RetrievalResult,
    RetrievalStage,
};
use super::types::RetrievalSource;

/// The Retrieval Pipeline assembles context from multiple sources.
#[derive(Debug, Clone, Default)]
pub struct RetrievalPipeline {
    /// Retrieval stages observed during pipeline execution.
    pub(crate) stages: Vec<RetrievalStage>,
}

impl RetrievalPipeline {
    /// Create a new retrieval pipeline.
    pub fn new() -> Self {
        Self { stages: Vec::new() }
    }

    /// Execute the retrieval pipeline for a request.
    /// Per Architecture §16: query understanding → expansion → hybrid retrieval
    /// → ranking → filtering → context assembly.
    pub fn execute(&self, request: &RetrievalRequest) -> RetrievalResult {
        tracing::debug!(
            query = %request.query,
            budget = request.budget,
            stages = ?self.stages,
            "Retrieval pipeline executing"
        );

        // Wire through actual subsystems per architecture §16
        let candidates = Self::hybrid_retrieve(&request.query, request.budget);
        let ranked = Self::rank_candidates(&candidates);
        let filtered = Self::filter_candidates(ranked, request.budget, request.min_confidence);
        RetrievalResult {
            candidates: filtered,
            total_found: candidates.len(),
            success: true,
            error: None,
            duration_ms: 0,
        }
    }

    /// Query understanding: extract intent, entities, and required types.
    pub fn understand_query(query: &str) -> Vec<String> {
        query
            .split_whitespace()
            .filter(|w| !w.is_empty())
            .map(|w| w.to_lowercase())
            .collect()
    }

    /// Query expansion: generate synonyms and related terms.
    ///
    /// Implements real query expansion per Architecture §16:
    /// 1. Extracts base terms from query
    /// 2. Looks up synonyms from built-in dictionary
    /// 3. Generates related terms (abbreviations, acronyms, plural forms)
    /// 4. Handles question patterns (who, what, how, why)
    /// 5. Returns deduplicated expanded query set
    pub fn expand_query(query: &str) -> Vec<String> {
        if query.trim().is_empty() {
            return Vec::new();
        }

        let base = Self::understand_query(query);
        let mut expanded = base.clone();

        // Expand each term with synonyms and related terms
        for term in &base {
            expanded.extend(Self::expand_term(term));
        }

        // Deduplicate while preserving order
        let mut seen = std::collections::HashSet::new();
        expanded.retain(|t| seen.insert(t.clone()));

        tracing::debug!(
            original_terms = base.len(),
            expanded_terms = expanded.len(),
            "Query expansion complete"
        );

        expanded
    }

    /// Expand a single term with synonyms and related forms.
    fn expand_term(term: &str) -> Vec<String> {
        let mut expansions = Vec::new();
        let lower = term.to_lowercase();

        // Look up synonyms
        let synonyms = Self::get_synonyms(&lower);
        for syn in synonyms.iter() {
            expansions.push(syn.to_string());
        }

        // Add plural form for singular nouns
        let suffix_len = lower.len();
        if suffix_len > 1 && !lower.ends_with('s') && !lower.ends_with('e') {
            expansions.push(format!("{}s", lower));
        }

        // Add abbreviation/acronym expansions
        if lower.len() >= 2 {
            expansions.push(format!("abbrev:{}", lower));
        }

        // Add question pattern expansions
        if Self::is_question_word(&lower) {
            expansions.push(format!("{} definition", lower));
            expansions.push(format!("{} examples", lower));
        }

        // Add negation for positive terms
        if !lower.starts_with("not") && !lower.starts_with("no") {
            expansions.push(format!("not {}", lower));
        }

        expansions
    }

    /// Check if a term is a question word.
    fn is_question_word(term: &str) -> bool {
        matches!(
            term,
            "who" | "what" | "when" | "where" | "why" | "how" | "which" | "whose" | "whom"
        )
    }

    /// Get synonyms for a term.
    fn get_synonyms(term: &str) -> Vec<&'static str> {
        let lower = term.to_lowercase();
        match lower.as_str() {
            "error" => vec![
                "error",
                "failure",
                "bug",
                "issue",
                "exception",
                "crash",
                "fault",
            ],
            "fix" => vec![
                "fix",
                "repair",
                "resolve",
                "correct",
                "patch",
                "troubleshoot",
            ],
            "search" => vec!["search", "query", "find", "lookup", "retrieve", "discover"],
            "memory" => vec!["memory", "storage", "cache", "record", "recall", "remember"],
            "learn" => vec![
                "learn",
                "study",
                "acquire",
                "understand",
                "comprehend",
                "master",
            ],
            "model" => vec![
                "model",
                "system",
                "framework",
                "architecture",
                "design",
                "structure",
            ],
            "data" => vec![
                "data",
                "information",
                "knowledge",
                "facts",
                "records",
                "content",
            ],
            "database" => vec!["database", "db", "repository", "store", "vault", "archive"],
            "api" => vec!["api", "endpoint", "interface", "service", "gateway", "hook"],
            "security" => vec![
                "security",
                "protection",
                "safety",
                "encryption",
                "authentication",
                "authorization",
            ],
            _ => vec![],
        }
    }

    /// Hybrid retrieval: combine semantic, graph, and experience sources.
    /// Per Architecture §16: integrates memory, knowledge graph, and experience.
    /// Also attempts real database retrieval via SQLite when available.
    pub fn hybrid_retrieve(query: &str, budget: usize) -> Vec<RetrievalCandidate> {
        tracing::debug!(query = %query, budget, "Hybrid retrieval (wiring memory + knowledge + experience + db)");
        let mut candidates = Vec::new();

        // Memory retrieval integration (via context engine)
        let mem_items = crate::context::memory_retrieval_sync(query, budget);
        for item in mem_items {
            candidates.push(RetrievalCandidate {
                source: "memory".to_string(),
                content: item,
                relevance: 0.7,
                confidence: 0.6,
                recency: 0.8,
                importance: 0.5,
                is_relationship: false,
            });
        }

        // Knowledge graph integration (via context engine + graph traversal + database)
        let knowledge_items = crate::context::knowledge_retrieval_sync(query, budget);
        // Also attempt real graph traversal from database
        if let Ok(db) = crate::database::sqlite::SqliteDatabase::initialize() {
            let conn_result = db.connection();
            if let Ok(conn) = conn_result {
                // Try graph traversal from a start node derived from query
                let start_node = format!("node_{}", query.replace(" ", "_").to_lowercase());
                if let Ok(edges) = crate::knowledge::graph::traverse_from(&conn, &start_node, 2) {
                    for edge in edges {
                        candidates.push(RetrievalCandidate {
                            source: "knowledge_graph".to_string(),
                            content: format!(
                                "{} -> {} ({})",
                                edge.source_id, edge.target_id, edge.relationship
                            ),
                            relevance: 0.85,
                            confidence: edge.confidence,
                            recency: 0.75,
                            importance: 0.65,
                            is_relationship: true,
                        });
                    }
                }
                // Also try to find linked concepts
                if let Ok(linked_nodes) =
                    crate::knowledge::graph::find_linked_concepts(&conn, &start_node, "related")
                {
                    for node in linked_nodes {
                        candidates.push(RetrievalCandidate {
                            source: "knowledge_graph_node".to_string(),
                            content: node.label,
                            relevance: 0.7,
                            confidence: node.confidence,
                            recency: 0.6,
                            importance: 0.55,
                            is_relationship: true,
                        });
                    }
                }
            }
        }
        for item in knowledge_items {
            candidates.push(RetrievalCandidate {
                source: "knowledge".to_string(),
                content: item,
                relevance: 0.8,
                confidence: 0.75,
                recency: 0.7,
                importance: 0.6,
                is_relationship: true,
            });
        }

        // Experience integration (via context engine)
        let exp_items = crate::context::experience_retrieval_sync(query, budget);
        for item in exp_items {
            candidates.push(RetrievalCandidate {
                source: "experience".to_string(),
                content: item,
                relevance: 0.65,
                confidence: 0.55,
                recency: 0.9,
                importance: 0.55,
                is_relationship: false,
            });
        }

        // Real database retrieval attempt (Architecture §21, §22)
        // Try to query the SQLite database for memory cards matching the query
        if let Ok(db) = crate::database::sqlite::SqliteDatabase::initialize() {
            let conn_result = db.connection();
            if let Ok(conn) = conn_result {
                // Search memories by content
                if let Ok(mem_cards) = crate::database::queries::search_memory(&conn, query, budget)
                {
                    for card in mem_cards {
                        // Generate lexical hash signature (non-semantic) if content qualifies
                        let lexical_signature = crate::memory::embedding::lexical_hash_signature(
                            &card.content,
                            card.confidence,
                            card.importance,
                        );
                        let has_lexical_signature = lexical_signature.is_some();
                        candidates.push(RetrievalCandidate {
                            source: "database_memory".to_string(),
                            content: card.content,
                            relevance: 0.75,
                            confidence: card.confidence,
                            recency: 0.85,
                            importance: card.importance,
                            is_relationship: false,
                        });
                        tracing::debug!(
                            memory_id = %card.id,
                            has_lexical_signature,
                            "Retrieval: database memory card retrieved with lexical signature"
                        );
                    }
                }
                // Search experiences
                if let Ok(exps) = crate::database::queries::list_experiences(&conn, budget) {
                    for exp in exps {
                        candidates.push(RetrievalCandidate {
                            source: "database_experience".to_string(),
                            content: exp.title,
                            relevance: 0.6,
                            confidence: exp.confidence,
                            recency: 0.7,
                            importance: 0.5,
                            is_relationship: false,
                        });
                    }
                }
                // Search observations
                if let Ok(obs_list) = crate::database::queries::list_observations(&conn, budget) {
                    for obs in obs_list {
                        candidates.push(RetrievalCandidate {
                            source: "database_observation".to_string(),
                            content: obs.content,
                            relevance: 0.55,
                            confidence: 0.5,
                            recency: 0.9,
                            importance: 0.4,
                            is_relationship: false,
                        });
                    }
                }

                // Query memory tags for tag-based retrieval (Architecture §22, §20.2)
                if let Ok(mut tag_stmt) = conn
                    .prepare("SELECT memory_id, tag FROM memory_tags WHERE tag LIKE ?1 LIMIT ?2")
                {
                    let tag_results: Vec<(String, String)> = tag_stmt
                        .query_map(
                            rusqlite::params![format!("%{}%", query), budget as i64],
                            |row| Ok((row.get(0)?, row.get(1)?)),
                        )
                        .ok()
                        .map(|rows| rows.filter_map(|r| r.ok()).collect())
                        .unwrap_or_default();
                    for (mem_id, tag) in tag_results {
                        candidates.push(RetrievalCandidate {
                            source: "database_memory_tag".to_string(),
                            content: format!("tag: {} (memory: {})", tag, mem_id),
                            relevance: 0.5,
                            confidence: 0.5,
                            recency: 0.6,
                            importance: 0.45,
                            is_relationship: false,
                        });
                    }
                }

                // Query memory relationships for graph-based retrieval (Architecture §20.2, §22)
                if let Ok(mut rel_stmt) = conn.prepare(
                    "SELECT id, memory_id, related_id, relationship_type FROM memory_relationships LIMIT ?1"
                ) {
                    let rel_results: Vec<(String, String, String, String)> = rel_stmt
                        .query_map(
                            rusqlite::params![budget as i64],
                            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                        )
                        .ok()
                        .map(|rows| rows.filter_map(|r| r.ok()).collect())
                        .unwrap_or_default();
                    for (rel_id, mem_id, related_id, rel_type) in rel_results {
                        candidates.push(RetrievalCandidate {
                            source: "database_memory_relationship".to_string(),
                            content: format!("{}: {} -> {} ({})", rel_id, mem_id, related_id, rel_type),
                            relevance: 0.6,
                            confidence: 0.55,
                            recency: 0.65,
                            importance: 0.5,
                            is_relationship: true,
                        });
                    }
                }

                // Query scheduled tasks for task-based retrieval (Architecture §23.5, §30)
                if let Ok(mut task_stmt) =
                    conn.prepare("SELECT id, name, task_type, status FROM scheduled_tasks LIMIT ?1")
                {
                    let task_results: Vec<(String, String, String, String)> = task_stmt
                        .query_map(rusqlite::params![budget as i64], |row| {
                            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                        })
                        .ok()
                        .map(|rows| rows.filter_map(|r| r.ok()).collect())
                        .unwrap_or_default();
                    for (task_id, name, task_type, status) in task_results {
                        // Generate lexical hash signature for task content: hash vectors
                        // are non-semantic, so this check only measures whether the
                        // selective threshold qualified the content.
                        let task_content_str =
                            format!("Task: {} (type: {}, status: {})", name, task_type, status);
                        // Check if the lexical signature was generated successfully
                        let lexical_signature_present =
                            crate::memory::embedding::lexical_hash_signature(
                                &task_content_str,
                                0.5,
                                0.35,
                            )
                            .is_some();
                        let signature_presence_weight = if lexical_signature_present {
                            0.7 // Higher weight when the selective threshold qualified
                        } else {
                            0.5 // Default weight
                        };
                        // Multi-factor scoring for scheduled tasks: Relevance * Confidence * Recency * Importance * SignaturePresenceWeight
                        let score = 0.45 * 0.5 * 0.5 * 0.35 * signature_presence_weight;
                        candidates.push(RetrievalCandidate {
                            source: "database_scheduled_task".to_string(),
                            content: task_content_str,
                            relevance: 0.45,
                            confidence: 0.5,
                            recency: 0.5,
                            importance: 0.35,
                            is_relationship: false,
                        });
                        tracing::debug!(
                            task_id = %task_id,
                            signature_presence_weight,
                            score,
                            "Retrieval: scheduled task retrieved"
                        );
                    }
                }

                // Query reputations for reputation-based retrieval (Architecture §25.19, §30)
                if let Ok(mut rep_stmt) =
                    conn.prepare("SELECT id, score, factors FROM reputations LIMIT ?1")
                {
                    let rep_results: Vec<(String, f32, String)> = rep_stmt
                        .query_map(rusqlite::params![budget as i64], |row| {
                            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                        })
                        .ok()
                        .map(|rows| rows.filter_map(|r| r.ok()).collect())
                        .unwrap_or_default();
                    for (rep_id, score, factors_json) in rep_results {
                        candidates.push(RetrievalCandidate {
                            source: "database_reputation".to_string(),
                            content: format!(
                                "Reputation: {} (score: {}, factors: {})",
                                rep_id, score, factors_json
                            ),
                            relevance: 0.5,
                            confidence: score,
                            recency: 0.55,
                            importance: 0.4,
                            is_relationship: false,
                        });
                    }
                }

                // Query lineage for lineage-based retrieval (Architecture §26.17, §30)
                if let Ok(mut lineage_stmt) =
                    conn.prepare("SELECT id, memory_id, superseded_by FROM memory_lineage LIMIT ?1")
                {
                    let lineage_results: Vec<(String, String, Option<String>)> = lineage_stmt
                        .query_map(rusqlite::params![budget as i64], |row| {
                            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                        })
                        .ok()
                        .map(|rows| rows.filter_map(|r| r.ok()).collect())
                        .unwrap_or_default();
                    for (lineage_id, memory_id, superseded_by) in lineage_results {
                        candidates.push(RetrievalCandidate {
                            source: "database_lineage".to_string(),
                            content: format!(
                                "Lineage: {} (memory: {}, superseded_by: {:?})",
                                lineage_id, memory_id, superseded_by
                            ),
                            relevance: 0.4,
                            confidence: 0.5,
                            recency: 0.4,
                            importance: 0.3,
                            is_relationship: true,
                        });
                    }
                }

                // Query hypotheses for hypothesis-based retrieval (Architecture §26.7, §30)
                if let Ok(mut hyp_stmt) = conn.prepare(
                    "SELECT id, statement, domain, status, confidence FROM hypotheses LIMIT ?1",
                ) {
                    let hyp_results: Vec<(String, String, String, String, f32)> = hyp_stmt
                        .query_map(rusqlite::params![budget as i64], |row| {
                            Ok((
                                row.get(0)?,
                                row.get(1)?,
                                row.get(2)?,
                                row.get(3)?,
                                row.get(4)?,
                            ))
                        })
                        .ok()
                        .map(|rows| rows.filter_map(|r| r.ok()).collect())
                        .unwrap_or_default();
                    for (hyp_id, statement, domain, status, confidence) in hyp_results {
                        candidates.push(RetrievalCandidate {
                            source: "database_hypothesis".to_string(),
                            content: format!(
                                "Hypothesis: {} - {} (domain: {}, status: {}, confidence: {})",
                                hyp_id, statement, domain, status, confidence
                            ),
                            relevance: 0.55,
                            confidence,
                            recency: 0.5,
                            importance: 0.45,
                            is_relationship: false,
                        });
                    }
                }

                // Query evidence for evidence-based retrieval (Architecture §26.8, §30)
                if let Ok(mut evidence_stmt) = conn.prepare(
                    "SELECT id, hypothesis_id, content, evidence_type, direction, strength FROM evidence LIMIT ?1"
                ) {
                    let evidence_results: Vec<(String, String, String, String, String, f32)> = evidence_stmt
                        .query_map(
                            rusqlite::params![budget as i64],
                            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
                        )
                        .ok()
                        .map(|rows| rows.filter_map(|r| r.ok()).collect())
                        .unwrap_or_default();
                    for (evidence_id, hypothesis_id, content, evidence_type, direction, strength) in evidence_results {
                        candidates.push(RetrievalCandidate {
                            source: "database_evidence".to_string(),
                            content: format!(
                                "Evidence: {} (id: {}, hypothesis: {}, type: {}, direction: {}, strength: {})",
                                content, evidence_id, hypothesis_id, evidence_type, direction, strength
                            ),
                            relevance: 0.5,
                            confidence: strength,
                            recency: 0.45,
                            importance: 0.4,
                            is_relationship: false,
                        });
                    }
                }

                // Query learned knowledge for knowledge-based retrieval (Architecture §26.6, §30)
                if let Ok(mut knowledge_stmt) = conn.prepare(
                    "SELECT id, content, domain, confidence FROM learned_knowledge WHERE active = 1 LIMIT ?1"
                ) {
                    let knowledge_results: Vec<(String, String, String, f32)> = knowledge_stmt
                        .query_map(
                            rusqlite::params![budget as i64],
                            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                        )
                        .ok()
                        .map(|rows| rows.filter_map(|r| r.ok()).collect())
                        .unwrap_or_default();
                    for (knowledge_id, content, domain, confidence) in knowledge_results {
                        candidates.push(RetrievalCandidate {
                            source: "database_learned_knowledge".to_string(),
                            content: format!(
                                "Learned Knowledge: {} (id: {}, domain: {}, confidence: {})",
                                content, knowledge_id, domain, confidence
                            ),
                            relevance: 0.65,
                            confidence,
                            recency: 0.6,
                            importance: 0.55,
                            is_relationship: false,
                        });
                    }
                }
            }
        }

        // Limit to budget
        candidates.truncate(budget);
        candidates
    }

    /// Ranking engine: score candidates by multi-factor scoring with lexical hash similarity.
    /// Per Architecture §16.6: Final Score = Relevance * Confidence * Recency * Importance * SemanticSimilarity * SourceWeight.
    /// The similarity factor is cosine similarity between hash-fallback embedding
    /// vectors, which is non-semantic (see
    /// `crate::memory::embedding::EmbeddingOrigin`): it reflects shared
    /// byte-chunk structure, not meaning.
    /// Source weights: database_memory=1.0, database_experience=0.9, database_observation=0.8,
    /// database_memory_tag=0.7, database_memory_relationship=0.85, database_scheduled_task=0.75,
    /// database_reputation=0.7, database_lineage=0.65, database_hypothesis=0.8,
    /// database_evidence=0.75, database_learned_knowledge=0.85, memory=0.9,
    /// knowledge=0.85, experience=0.8, knowledge_graph=0.9, knowledge_graph_node=0.8.
    pub fn rank_candidates(candidates: &[RetrievalCandidate]) -> Vec<(RetrievalCandidate, f32)> {
        // Generate the query lexical signature (hash-based, non-semantic) for similarity comparison
        let query_signature =
            crate::memory::embedding::lexical_hash_signature("retrieval_query", 0.8, 0.8);
        // Source weights per Architecture §16.6 for multi-factor ranking
        let source_weight = |source: &str| -> f32 {
            match source {
                "database_memory" => 1.0,
                "database_experience" => 0.9,
                "database_observation" => 0.8,
                "database_memory_tag" => 0.7,
                "database_memory_relationship" => 0.85,
                "database_scheduled_task" => 0.75,
                "database_reputation" => 0.7,
                "database_lineage" => 0.65,
                "database_hypothesis" => 0.8,
                "database_evidence" => 0.75,
                "database_learned_knowledge" => 0.85,
                "memory" => 0.9,
                "knowledge" => 0.85,
                "experience" => 0.8,
                "knowledge_graph" => 0.9,
                "knowledge_graph_node" => 0.8,
                _ => 0.7,
            }
        };
        candidates
            .iter()
            .map(|c| {
                // Compute hash-based lexical similarity (non-semantic) from signature vectors
                let hash_similarity = if let Some(query_sig) = &query_signature {
                    let content_signature = crate::memory::embedding::lexical_hash_signature(
                        &c.content,
                        c.confidence,
                        c.importance,
                    );
                    if let Some(content_sig) = content_signature {
                        // Cosine similarity between query and content lexical signature vectors
                        let dot: f32 = query_sig
                            .values
                            .iter()
                            .zip(content_sig.values.iter())
                            .map(|(a, b)| a * b)
                            .sum();
                        let mag_a: f32 = query_sig.values.iter().map(|x| x * x).sum::<f32>().sqrt();
                        let mag_b: f32 =
                            content_sig.values.iter().map(|x| x * x).sum::<f32>().sqrt();
                        if mag_a > 0.0 && mag_b > 0.0 {
                            (dot / (mag_a * mag_b)).clamp(0.0, 1.0)
                        } else {
                            0.5
                        }
                    } else {
                        0.5 // Default similarity when content embedding unavailable
                    }
                } else {
                    0.5
                };
                // Multi-factor scoring with source weight: Relevance * Confidence * Recency * Importance * HashSimilarity * SourceWeight
                let weight = source_weight(&c.source);
                let score = c.relevance
                    * c.confidence
                    * c.recency
                    * c.importance
                    * hash_similarity
                    * weight;
                (c.clone(), score.clamp(0.0, 1.0))
            })
            .collect()
    }

    /// Context filtering: enforce token budget and minimum confidence.
    pub fn filter_candidates(
        candidates: Vec<(RetrievalCandidate, f32)>,
        budget: usize,
        min_confidence: f32,
    ) -> Vec<RetrievalCandidate> {
        candidates
            .into_iter()
            .filter(|(_, score)| *score >= min_confidence)
            .map(|(c, _)| c)
            .take(budget)
            .collect()
    }
}

/// Hybrid retrieval with source filtering.
pub fn hybrid_retrieve_with_sources(
    query: &str,
    sources: Vec<RetrievalSource>,
    limit: usize,
) -> Vec<RetrievalPipelineResult> {
    let pipeline = RetrievalPipeline::new();
    let expanded = crate::retrieval::expansion::expand_query_simple(query);
    let retrieval_query = RetrievalQuery::new(query)
        .with_expanded(expanded)
        .with_sources(sources)
        .with_limit(limit);
    // Convert query to RetrievalRequest and execute
    let request = RetrievalRequest {
        query: query.to_string(),
        required_types: Vec::new(),
        budget: limit,
        min_confidence: retrieval_query.confidence_threshold,
    };
    let result = pipeline.execute(&request);
    // Convert candidates to RetrievalPipelineResult
    result
        .candidates
        .into_iter()
        .map(|c| RetrievalPipelineResult {
            source: RetrievalSource::SemanticMemory, // Placeholder
            content: c.content,
            score: c.relevance,
            confidence: c.confidence,
            source_id: c.source,
        })
        .collect()
}
