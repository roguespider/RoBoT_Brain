//! Content-retrieval stage: replace provider snippets with the pages' own text,
//! bounded by the remainder of the mode budget.

use std::time::Duration;

use super::engine::ResearchPipeline;

impl ResearchPipeline {
    /// Fetch the pages behind the capped sources, bounded by the mode budget.
    ///
    /// Provider snippets are search-engine summaries; the evidence packet should
    /// carry the page's own text. With Jina configured, hosted extraction does
    /// the cleaning; otherwise the text is fetched plainly and sanitized
    /// locally. A source whose content cannot be retrieved keeps its sanitized
    /// snippet, so the packet degrades honestly instead of silently shrinking.
    pub(super) async fn enrich_source_contents(
        &self,
        sources: &mut [crate::research::Source],
        budget: Duration,
    ) {
        if sources.is_empty() {
            return;
        }
        #[cfg(feature = "http")]
        {
            if budget.is_zero() {
                tracing::debug!(
                    "Content-retrieval budget exhausted; sources keep their provider snippets"
                );
                return;
            }
            let jina = crate::research::jina::JinaProvider::new();
            let use_jina = jina.is_configured();
            let retrieve_all = async {
                for source in sources.iter_mut() {
                    let retrieved = if use_jina {
                        jina.extract(&source.url).await
                    } else {
                        plain_text_content(&source.url).await
                    };
                    match retrieved {
                        Ok(text) => {
                            let (bounded, truncated) =
                                crate::research::sanitize::truncate_with_marker(
                                    &text,
                                    crate::research::sanitize::MAX_CONTENT_CHARS,
                                );
                            if truncated {
                                tracing::debug!(
                                    url = %source.url,
                                    "Source content exceeded the per-source character budget and was truncated"
                                );
                            }
                            source.content = bounded;
                        }
                        Err(e) => {
                            tracing::debug!(
                                url = %source.url,
                                error = %e,
                                "Content retrieval failed; source keeps its provider snippet"
                            );
                        }
                    }
                }
            };
            match tokio::time::timeout(budget, retrieve_all).await {
                Ok(()) => {}
                Err(_) => {
                    tracing::debug!(
                        "Content-retrieval stage exceeded the remaining mode budget; remaining sources keep their snippets"
                    );
                }
            }
        }
        #[cfg(not(feature = "http"))]
        {
            tracing::debug!(
                ?budget,
                "Content retrieval is unavailable without the http feature; sources keep provider snippets"
            );
        }
    }
}

/// Fetch a URL and return its sanitized text (the non-Jina content path).
///
/// The body runs through the full sanitization pass so fetched page content
/// receives the same defense as provider snippets (Rule 9).
#[cfg(feature = "http")]
async fn plain_text_content(url: &str) -> Result<String, crate::research::errors::ResearchError> {
    let raw = crate::research::http::get_text("content_retrieval", url).await?;
    let text = crate::research::sanitize::sanitize_text(&raw);
    if text.trim().is_empty() {
        return Err(
            crate::research::errors::ResearchError::ContentExtractionFailed {
                url: url.to_string(),
            },
        );
    }
    Ok(text)
}
