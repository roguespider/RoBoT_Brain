//! Retrieval request and result types — Per Architecture Chapter 16.
//!
//! Stage enum, request/candidate/result contracts, and the source-based
//! query/result types merged from the original retrieval_pipeline module.

use super::types::RetrievalSource;

/// Retrieval stages per Architecture §16.4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RetrievalStage {
    /// Understand the query.
    QueryUnderstanding,
    /// Expand the query.
    QueryExpansion,
    /// Search semantic memory.
    SemanticSearch,
    /// Search episodic memory.
    EpisodicSearch,
    /// Search experience memory.
    ExperienceSearch,
    /// Search procedural/skill memory.
    SkillSearch,
    /// Search archive memory.
    ArchiveSearch,
    /// Generate candidates from all sources.
    CandidateGeneration,
    /// Rank candidates.
    Ranking,
    /// Filter by relevance and confidence.
    Filtering,
    /// Assemble final context package.
    ContextAssembly,
}

/// A retrieval request from the Context Engine.
#[derive(Debug, Clone, PartialEq)]
pub struct RetrievalRequest {
    /// The query or goal being pursued.
    pub query: String,
    /// Required knowledge types.
    pub required_types: Vec<String>,
    /// Token budget for this retrieval.
    pub budget: usize,
    /// Minimum confidence threshold.
    pub min_confidence: f32,
}

impl RetrievalRequest {
    /// Create a new retrieval request.
    pub fn new(query: impl Into<String>) -> Self {
        Self {
            query: query.into(),
            required_types: Vec::new(),
            budget: 100,
            min_confidence: 0.5,
        }
    }

    /// Add a required knowledge type.
    pub fn with_type(mut self, kind: impl Into<String>) -> Self {
        self.required_types.push(kind.into());
        self
    }

    /// Set the token budget.
    pub fn with_budget(mut self, budget: usize) -> Self {
        self.budget = budget;
        self
    }

    /// Set the minimum confidence.
    pub fn with_min_confidence(mut self, confidence: f32) -> Self {
        self.min_confidence = confidence.clamp(0.0, 1.0);
        self
    }
}

/// A single retrieved candidate before ranking.
#[derive(Debug, Clone, PartialEq)]
pub struct RetrievalCandidate {
    /// Source of the candidate.
    pub source: String,
    /// Content or reference.
    pub content: String,
    /// Relevance score (0.0 - 1.0).
    pub relevance: f32,
    /// Confidence in the content.
    pub confidence: f32,
    /// Recency score.
    pub recency: f32,
    /// Importance score.
    pub importance: f32,
    /// Whether this is a relationship reference.
    pub is_relationship: bool,
}

/// The result of a retrieval operation.
#[derive(Debug, Clone, PartialEq)]
pub struct RetrievalResult {
    /// Candidates selected for context.
    pub candidates: Vec<RetrievalCandidate>,
    /// Total candidates found before filtering.
    pub total_found: usize,
    /// Whether retrieval succeeded.
    pub success: bool,
    /// Error message if retrieval failed.
    pub error: Option<String>,
    /// Duration of retrieval in milliseconds.
    pub duration_ms: u64,
}

/// A retrieval query with expanded terms.
#[derive(Debug, Clone, PartialEq)]
pub struct RetrievalQuery {
    /// Original query string.
    pub original: String,
    /// Expanded query terms.
    pub expanded: Vec<String>,
    /// Source filters.
    pub sources: Vec<RetrievalSource>,
    /// Maximum results.
    pub limit: usize,
    /// Confidence threshold for filtering.
    pub confidence_threshold: f32,
}

impl RetrievalQuery {
    /// Create a new retrieval query.
    pub fn new(query: &str) -> Self {
        Self {
            original: query.to_string(),
            expanded: Vec::new(),
            sources: vec![
                RetrievalSource::SemanticMemory,
                RetrievalSource::EpisodicMemory,
                RetrievalSource::ExperienceMemory,
            ],
            limit: 10,
            confidence_threshold: 0.5,
        }
    }

    /// Add expanded terms.
    pub fn with_expanded(mut self, terms: Vec<String>) -> Self {
        self.expanded = terms;
        self
    }

    /// Set source filters.
    pub fn with_sources(mut self, sources: Vec<RetrievalSource>) -> Self {
        self.sources = sources;
        self
    }

    /// Set result limit.
    pub fn with_limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }
}

/// A retrieval result with ranking score (from retrieval_pipeline/ merge).
#[derive(Debug, Clone, PartialEq)]
pub struct RetrievalPipelineResult {
    /// Source of the result.
    pub source: RetrievalSource,
    /// Content of the result.
    pub content: String,
    /// Relevance score (0.0 to 1.0).
    pub score: f32,
    /// Confidence score.
    pub confidence: f32,
    /// Source identifier.
    pub source_id: String,
}
