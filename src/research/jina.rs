#[cfg(feature = "http")]
use crate::research::errors::ResearchError;
#[cfg(feature = "http")]
use crate::research::provider::SearchResult;

/// Jina embeddings model used for reranking (R4).
#[cfg(feature = "http")]
const EMBEDDINGS_MODEL: &str = "jina-embeddings-v3";

#[derive(Debug)]
#[cfg(feature = "http")]
pub struct JinaProvider {
    api_key: Option<String>,
}

#[cfg(feature = "http")]
impl Default for JinaProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "http")]
impl JinaProvider {
    pub fn new() -> Self {
        Self {
            api_key: crate::research::get_config().jina_api_key.clone(),
        }
    }

    /// Whether hosted extraction is configured (R4).
    pub fn is_configured(&self) -> bool {
        crate::research::get_config().has_jina()
    }

    /// Extract clean text for a URL via Jina.
    ///
    /// The extracted text is sanitized before it can enter an evidence packet:
    /// Jina returns the page's readable content, and that content is still
    /// untrusted web data (Rule 9).
    pub async fn extract(&self, url: &str) -> Result<String, ResearchError> {
        let Some(key) = self.api_key.as_deref() else {
            return Err(ResearchError::ProviderUnavailable {
                provider: "jina (set JINA_API_KEY to enable hosted extraction)".into(),
            });
        };
        if !crate::research::sanitize::is_citable_url(url) {
            return Err(ResearchError::ContentExtractionFailed {
                url: url.to_string(),
            });
        }
        let http = crate::research::http::client("jina")?;
        let response = http
            .post("https://r.jina.ai/")
            .header("Authorization", format!("Bearer {key}"))
            .header("Accept", "text/plain")
            .body(url.to_string())
            .send()
            .await
            .map_err(|e| crate::research::http::transport_error("jina", e))?;
        if !response.status().is_success() {
            return Err(crate::research::http::status_error(
                "jina",
                response.status(),
            ));
        }
        let text = response
            .text()
            .await
            .map_err(|e| crate::research::http::transport_error("jina", e))?;
        if text.trim().is_empty() {
            return Err(ResearchError::ContentExtractionFailed {
                url: url.to_string(),
            });
        }
        Ok(crate::research::sanitize::sanitize_text(&text))
    }

    /// Reorder results by relevance (R4 reranking).
    ///
    /// This is the ordering used when embeddings are unavailable: the provider
    /// orders by its own relevance, so the sequence order carries the rank.
    pub fn rerank(&self, results: Vec<SearchResult>) -> Vec<SearchResult> {
        let mut sorted = results;
        sorted.sort_by(|a, b| {
            b.relevance
                .partial_cmp(&a.relevance)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        sorted
    }

    /// Embed a batch of texts through the Jina embeddings API.
    ///
    /// Key-gated: with no `JINA_API_KEY` configured this returns an honest
    /// `ProviderUnavailable` error rather than fabricated vectors. The response
    /// is validated to contain exactly one vector per input, ordered by the
    /// API's `index` field.
    pub async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ResearchError> {
        let Some(key) = self.api_key.as_deref() else {
            return Err(ResearchError::ProviderUnavailable {
                provider: "jina embeddings (set JINA_API_KEY to enable)".into(),
            });
        };
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let http = crate::research::http::client("jina")?;
        let response = http
            .post("https://api.jina.ai/v1/embeddings")
            .header("Authorization", format!("Bearer {key}"))
            .header("Content-Type", "application/json")
            .json(&serde_json::json!({
                "model": EMBEDDINGS_MODEL,
                "input": texts,
            }))
            .send()
            .await
            .map_err(|e| crate::research::http::transport_error("jina", e))?;
        if !response.status().is_success() {
            return Err(crate::research::http::status_error(
                "jina",
                response.status(),
            ));
        }
        let payload: serde_json::Value = response
            .json()
            .await
            .map_err(|e| crate::research::http::transport_error("jina", e))?;
        let data = payload
            .get("data")
            .and_then(serde_json::Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut vectors: Vec<(usize, Vec<f32>)> = Vec::new();
        for (position, item) in data.iter().enumerate() {
            let index = item
                .get("index")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(position as u64) as usize;
            let embedding: Vec<f32> = item
                .get("embedding")
                .and_then(serde_json::Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(serde_json::Value::as_f64)
                        .map(|value| value as f32)
                        .collect()
                })
                .unwrap_or_default();
            if embedding.is_empty() {
                return Err(ResearchError::ProviderError {
                    provider: "jina".into(),
                    message: "embeddings response omitted a vector for an input".into(),
                });
            }
            vectors.push((index, embedding));
        }
        if vectors.len() != texts.len() {
            return Err(ResearchError::ProviderError {
                provider: "jina".into(),
                message: format!(
                    "embeddings response returned {} vectors for {} inputs",
                    vectors.len(),
                    texts.len()
                ),
            });
        }
        vectors.sort_by_key(|pair| pair.0);
        Ok(vectors.into_iter().map(|pair| pair.1).collect())
    }

    /// Reorder results by embedding similarity to the query (R4 reranking).
    ///
    /// Key-gated through [`JinaProvider::embed`]: when Jina is not configured
    /// this returns an honest `ProviderUnavailable` error and the caller falls
    /// back to the relevance ordering. Vectors are never fabricated.
    pub async fn rerank_by_embeddings(
        &self,
        query: &str,
        results: Vec<SearchResult>,
    ) -> Result<Vec<SearchResult>, ResearchError> {
        if results.is_empty() {
            return Ok(results);
        }
        let mut inputs: Vec<String> = Vec::with_capacity(results.len() + 1);
        inputs.push(query.to_string());
        for result in &results {
            inputs.push(format!("{} {}", result.title, result.snippet));
        }
        let vectors = self.embed(&inputs).await?;
        let query_vector = &vectors[0];
        let mut scored: Vec<(f32, SearchResult)> = vectors[1..]
            .iter()
            .zip(results)
            .map(|(vector, result)| (cosine_similarity(query_vector, vector), result))
            .collect();
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(scored.into_iter().map(|pair| pair.1).collect())
    }
}

/// Cosine similarity between two embeddings, bounded to 0.0-1.0.
///
/// Unequal or empty dimensions score 0.0 rather than panicking: a malformed
/// vector is a data problem the reranker survives, not a crash.
#[cfg(feature = "http")]
fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b: f32 = b.iter().map(|y| y * y).sum::<f32>().sqrt();
    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }
    (dot / (norm_a * norm_b)).clamp(0.0, 1.0)
}
