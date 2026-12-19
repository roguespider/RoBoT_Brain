// /src/CoObOpLoop/opportunity/http.rs
// HTTP helpers for opportunity adapters.
//
// Shared HTTP client with proper timeouts and User-Agent header.
// Exponential backoff retry for resilient external fetches.
// GitHub URL builder that uses GITHUB_TOKEN when available.

#[cfg(feature = "http")]
use std::thread;
#[cfg(feature = "http")]
use std::time::Duration;

/// Shared HTTP client with proper timeouts and User-Agent header.
/// Returns None when the http feature is disabled.
#[cfg(feature = "http")]
pub fn build_http_client() -> Option<reqwest::blocking::Client> {
    // Timed out requests must fail fast: discovery runs inside cognitive
    // cycles that share the MCP server's sequential request loop, so a
    // hung fetch would stall every in-flight tool call.
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .connect_timeout(Duration::from_secs(5))
        .user_agent("RoBoT-Brain/1.0")
        .build()
        .ok()
}

/// Exponential backoff retry: tries a closure up to max_retries times.
/// Delays: 1s, 2s, 4s (doubling).
/// Returns Ok(value) on first success, or Err from the last attempt.
#[cfg(feature = "http")]
pub fn retry_with_backoff<F, T>(mut f: F, max_retries: u32) -> Result<T, String>
where
    F: FnMut() -> Result<T, String>,
{
    let mut delay = Duration::from_secs(1);
    for attempt in 0..=max_retries {
        match f() {
            Ok(value) => return Ok(value),
            Err(e) => {
                if attempt == max_retries {
                    return Err(e);
                }
                tracing::debug!(
                    attempt = attempt + 1,
                    max_retries = max_retries,
                    delay_ms = delay.as_millis(),
                    error = %e,
                    "Retrying after delay"
                );
                thread::sleep(delay);
                delay = Duration::from_millis(delay.as_millis() as u64 * 2);
            }
        }
    }
    Err("exhausted retries".to_string())
}

/// Build a GitHub API URL from a search query, using GITHUB_TOKEN if set.
/// When the token is available, uses the authenticated GitHub API endpoint.
/// When no token, falls back to public GitHub search URL.
#[cfg(feature = "http")]
pub fn build_github_url(source_url: &str) -> String {
    if github_token_active() {
        let query = extract_query_param(source_url, "q");
        let encoded_query = urlencoding::encode(&query);
        return format!("https://api.github.com/search/issues?q={encoded_query}&per_page=10");
    }
    source_url.to_string()
}

/// Check if GITHUB_TOKEN is set and non-empty.
#[cfg(feature = "http")]
pub fn github_token_active() -> bool {
    std::env::var("GITHUB_TOKEN")
        .map(|t| !t.is_empty())
        .unwrap_or(false)
}

/// Extract a query parameter value from a URL string.
#[cfg(feature = "http")]
pub fn extract_query_param(url: &str, key: &str) -> String {
    if let Ok(parsed) = url::Url::parse(url) {
        for (k, v) in parsed.query_pairs() {
            if k == key {
                return v.into_owned();
            }
        }
    }
    String::new()
}

/// Adapter fetch with retry: wraps the adapter fetch in a retry_with_backoff call.
/// Convenience function for adapters that need a single retry layer.
#[cfg(feature = "http")]
pub fn adapter_fetch_with_retry<F>(
    mut fetch_fn: F,
    max_retries: u32,
) -> Result<Vec<super::types::Opportunity>, String>
where
    F: FnMut() -> Vec<super::types::Opportunity>,
{
    retry_with_backoff(
        || {
            let opportunities = fetch_fn();
            if opportunities.is_empty() {
                // Empty result is not an error; return Ok with empty vec.
                return Ok(opportunities);
            }
            Ok(opportunities)
        },
        max_retries,
    )
}
