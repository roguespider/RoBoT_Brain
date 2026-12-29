use crate::research::errors::ResearchError;

/// Search source types for categorizing web search results
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SearchSource {
    /// General web search
    Web,
    /// News search
    News,
    /// Reddit search
    Reddit,
    /// Hacker News search
    HN,
    /// Wikipedia search
    Wikipedia,
}

/// Search query parameters
///
/// The bounds a provider must enforce: `max_results` caps the result list,
/// `language`/`region` filter where the underlying provider API exposes such a
/// filter. The trait method takes this struct so no provider can ignore the
/// bounds a caller asked for.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SearchQuery {
    /// The search query string
    pub query: String,
    /// The source type to search
    pub source: SearchSource,
    /// Maximum number of results to return
    pub max_results: usize,
    /// Optional language filter
    pub language: Option<String>,
    /// Optional region filter
    pub region: Option<String>,
}

impl SearchQuery {
    /// Spec default for `max_results` (research_engine.md: "Default 10,
    /// bounded by context").
    pub const DEFAULT_MAX_RESULTS: usize = 10;

    /// Construct a query with an explicit result ceiling and no language or
    /// region filter.
    ///
    /// The ceiling is clamped to at least one result: a caller that asks for
    /// zero results gets one, because an empty request is a mistake, not a
    /// contract.
    pub fn new(query: impl Into<String>, source: SearchSource, max_results: usize) -> Self {
        Self {
            query: query.into(),
            source,
            max_results: max_results.max(1),
            language: None,
            region: None,
        }
    }
}

/// Search result item
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SearchResult {
    /// Title of the result
    pub title: String,
    /// URL of the result
    pub url: String,
    /// Snippet/description of the result
    pub snippet: String,
    /// Relevance score
    pub relevance: f32,
    /// Source type
    pub source: SearchSource,
}

/// Aggregated search results
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SearchResults {
    /// List of search results
    pub results: Vec<SearchResult>,
    /// Provider name
    pub provider: String,
    /// Original query string
    pub query: String,
    /// Timestamp of retrieval
    pub retrieved_at: chrono::DateTime<chrono::Utc>,
}

/// Search provider trait for implementing search functionality
pub trait SearchProvider: Send + Sync {
    /// Search using the bounded query parameters and return results.
    ///
    /// Implementations enforce `query.max_results` and, where the underlying
    /// provider API exposes them, `query.language`/`query.region`.
    fn search(
        &self,
        query: &SearchQuery,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SearchResults, ResearchError>> + Send>,
    >;
    /// Get the name of this provider
    fn name(&self) -> &str;
    /// Check if this provider supports the given search source
    fn supports(&self, source: SearchSource) -> bool;
}
