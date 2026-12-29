use crate::research::errors::ResearchError;
use crate::research::provider::{SearchProvider, SearchQuery, SearchResult, SearchResults, SearchSource};

pub struct MockProvider {
    results: Vec<SearchResult>,
}

impl MockProvider {
    pub fn new(results: Vec<SearchResult>) -> Self {
        Self { results }
    }
}

impl SearchProvider for MockProvider {
    fn search(
        &self,
        query: &SearchQuery,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SearchResults, ResearchError>> + Send>,
    > {
        let query_text = query.query.clone();
        tracing::debug!(query = %query_text, "Mock search");
        // Enforce the caller's result ceiling on the canned rows, exactly as
        // the live adapters enforce it on provider responses.
        let mut results = self.results.clone();
        results.truncate(query.max_results);
        Box::pin(async move {
            Ok(SearchResults {
                results,
                provider: "mock".to_string(),
                query: query_text,
                retrieved_at: chrono::Utc::now(),
            })
        })
    }

    fn name(&self) -> &str {
        "mock"
    }

    fn supports(&self, source: SearchSource) -> bool {
        source == SearchSource::Web
    }
}
