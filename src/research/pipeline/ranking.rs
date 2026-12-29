//! Ordering of provider search results: Jina embedding reranking when
//! configured, otherwise the pipeline's own relevance ordering (R4/R5).

use crate::research::provider::SearchResult;

/// Rank results by relevance, applying the Jina embedding reranker when it is
/// configured (R4), falling back to relevance ordering if the embeddings call
/// fails or Jina is not configured.
pub(super) async fn rank_results(query: &str, results: Vec<SearchResult>) -> Vec<SearchResult> {
    #[cfg(feature = "http")]
    {
        let jina = crate::research::jina::JinaProvider::new();
        if jina.is_configured() {
            let candidates = results.clone();
            match jina.rerank_by_embeddings(query, candidates).await {
                Ok(reranked) => reranked,
                Err(e) => {
                    tracing::debug!(
                        error = %e,
                        "Jina embedding rerank failed; falling back to relevance ordering"
                    );
                    jina.rerank(results)
                }
            }
        } else {
            sort_by_relevance(results)
        }
    }
    #[cfg(not(feature = "http"))]
    {
        sort_by_relevance(results)
    }
}

/// Order results by descending relevance, highest first (R5).
fn sort_by_relevance(results: Vec<SearchResult>) -> Vec<SearchResult> {
    let mut sorted = results;
    sorted.sort_by(|a, b| {
        b.relevance
            .partial_cmp(&a.relevance)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    sorted
}
