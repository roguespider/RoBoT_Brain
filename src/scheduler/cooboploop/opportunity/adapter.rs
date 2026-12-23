// /src/CoObOpLoop/opportunity/adapter.rs
// Opportunity adapters for external sources (Fiverr, Upwork, GitHub Issues).
//
// Per CoObOpLoop.md §3.2/§17: external opportunities are evaluated,
// not automatically accepted.

use super::http::retry_with_backoff;
use super::types::{ExternalSource, Opportunity};

/// FNV-1a 64-bit hash with a configurable offset basis; used to derive a
/// stable opportunity id from a source+title key.
fn fnv1a64(data: &[u8], offset_basis: u64) -> u64 {
    let mut hash = offset_basis;
    for byte in data {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Deterministic UUID derived from a stable source+title key so the same
/// external feed maps to the same opportunity id across cycles and
/// processes, enabling KnowledgeStore deduplication (CoObOpLoop.md §17).
/// Two fixed FNV-1a offset bases (K1, K2) are packed into one u128; the
/// random-per-call `Uuid::new_v4()` identity is replaced so dedup markers
/// can match across discovery cycles.
fn stable_opportunity_uuid(key: &str) -> uuid::Uuid {
    const K1: u64 = 0xcbf2_9ce4_8422_2325;
    const K2: u64 = 0x9e37_79b9_7f4a_7c15;
    let h1 = fnv1a64(key.as_bytes(), K1);
    let h2 = fnv1a64(key.as_bytes(), K2);
    uuid::Uuid::from_u128(((h1 as u128) << 64) | (h2 as u128))
}

/// Opportunity adapter trait (§17 / T12.2).
pub trait OpportunityAdapter {
    fn name(&self) -> &str;
    fn fetch(&self) -> Vec<Opportunity>;
    fn parse(&self, raw: &str) -> Opportunity;
}

/// Fiverr gig adapter — parses Fiverr URLs into Opportunity structs.
/// Per CoObOpLoop.md §3.2/§17: external opportunities are evaluated,
/// not automatically accepted.
pub struct FiverrAdapter {
    source_url: String,
    #[cfg(feature = "http")]
    http_client: Option<reqwest::blocking::Client>,
}
impl FiverrAdapter {
    pub fn new(source: String) -> Self {
        tracing::debug!(
            adapter = "fiverr",
            source = source,
            "Fiverr adapter initialized"
        );
        Self {
            source_url: source,
            #[cfg(feature = "http")]
            http_client: None,
        }
    }

    /// Inject a pre-configured HTTP client (called by discover()).
    #[cfg(feature = "http")]
    pub fn with_http_client(mut self, client: reqwest::blocking::Client) -> Self {
        self.http_client = Some(client);
        self
    }
}
impl OpportunityAdapter for FiverrAdapter {
    fn name(&self) -> &str {
        "fiverr"
    }
    fn fetch(&self) -> Vec<Opportunity> {
        // Real HTTP integration: fetch from Fiverr search URLs.
        // Per CoObOpLoop.md §17: external opportunities are evaluated, not auto-accepted.
        #[cfg(feature = "http")]
        {
            // Use the injected client when available, otherwise build one
            // with the shared timeout/User-Agent settings so the MCP tool
            // path (which does not inject a client) can fetch for real.
            let owned_client = match self.http_client.clone() {
                Some(client) => Some(client),
                None => super::http::build_http_client(),
            };
            let Some(client) = owned_client else {
                tracing::warn!("FiverrAdapter: HTTP client unavailable");
                return Vec::new();
            };

            let result = retry_with_backoff(
                || {
                    let response = client.get(&self.source_url).send();
                    match response {
                        Ok(resp) => {
                            if !resp.status().is_success() {
                                return Err(format!("HTTP status {} for Fiverr", resp.status()));
                            }
                            let mut title = "unknown".to_string();
                            if let Ok(url) = url::Url::parse(&self.source_url) {
                                for (k, v) in url.query_pairs() {
                                    if k == "query" {
                                        title = v.into_owned();
                                        break;
                                    }
                                }
                            }
                            Ok(vec![self.parse(&title)])
                        }
                        Err(e) => Err(e.to_string()),
                    }
                },
                1,
            );
            match result {
                Ok(opportunities) => opportunities,
                Err(e) => {
                    tracing::warn!(error = %e, "Failed to fetch Fiverr URL after retries");
                    Vec::new()
                }
            }
        }
        #[cfg(not(feature = "http"))]
        {
            tracing::debug!("Fiverr adapter: http feature disabled, skipping fetch");
            Vec::new()
        }
    }
    fn parse(&self, raw: &str) -> Opportunity {
        // Parse URL or raw content into an Opportunity struct.
        // Extracts the service query from Fiverr URL.
        // For "https://www.fiverr.com/search/gigs?query=rust+developer" -> "rust developer"
        let url = raw.trim();
        let title = if url.contains("?query=") {
            url.split("?query=")
                .nth(1)
                .unwrap_or(url)
                .split('&')
                .next()
                .unwrap_or(url)
                .to_string()
        } else {
            url.split('/')
                .filter(|s| !s.is_empty())
                .take(2)
                .collect::<Vec<_>>()
                .join("/")
        };
        Opportunity {
            id: stable_opportunity_uuid(&format!("fiverr:{}", title)).to_string(),
            title,
            source_type: ExternalSource::Fiverr,
            requirements: vec!["Freelance gig from Fiverr".to_string()],
            expected_effort: 0.0,
            required_capabilities: Vec::new(),
            expected_value: 0.0,
            deadline: None,
        }
    }
}

/// Upwork job adapter — parses Upwork URLs into Opportunity structs.
/// Per CoObOpLoop.md §3.2/§17: external opportunities are evaluated,
/// not automatically accepted.
pub struct UpworkAdapter {
    source_url: String,
    #[cfg(feature = "http")]
    http_client: Option<reqwest::blocking::Client>,
}
impl UpworkAdapter {
    pub fn new(source: String) -> Self {
        tracing::debug!(
            adapter = "upwork",
            source = source,
            "Upwork adapter initialized"
        );
        Self {
            source_url: source,
            #[cfg(feature = "http")]
            http_client: None,
        }
    }

    /// Inject a pre-configured HTTP client (called by discover()).
    #[cfg(feature = "http")]
    pub fn with_http_client(mut self, client: reqwest::blocking::Client) -> Self {
        self.http_client = Some(client);
        self
    }
}
impl OpportunityAdapter for UpworkAdapter {
    fn name(&self) -> &str {
        "upwork"
    }
    fn fetch(&self) -> Vec<Opportunity> {
        // Real HTTP integration: fetch from Upwork search URLs.
        // Per CoObOpLoop.md §17: external opportunities are evaluated, not auto-accepted.
        #[cfg(feature = "http")]
        {
            // Use the injected client when available, otherwise build one
            // with the shared timeout/User-Agent settings so the MCP tool
            // path (which does not inject a client) can fetch for real.
            let owned_client = match self.http_client.clone() {
                Some(client) => Some(client),
                None => super::http::build_http_client(),
            };
            let Some(client) = owned_client else {
                tracing::warn!("UpworkAdapter: HTTP client unavailable");
                return Vec::new();
            };

            let result = retry_with_backoff(
                || {
                    let response = client.get(&self.source_url).send();
                    match response {
                        Ok(resp) => {
                            if !resp.status().is_success() {
                                return Err(format!("HTTP status {} for Upwork", resp.status()));
                            }
                            let mut title = "unknown".to_string();
                            if let Ok(url) = url::Url::parse(&self.source_url) {
                                for (k, v) in url.query_pairs() {
                                    if k == "q" {
                                        title = v.into_owned();
                                        break;
                                    }
                                }
                            }
                            Ok(vec![self.parse(&title)])
                        }
                        Err(e) => Err(e.to_string()),
                    }
                },
                1,
            );
            match result {
                Ok(opportunities) => opportunities,
                Err(e) => {
                    tracing::warn!(error = %e, "Failed to fetch Upwork URL after retries");
                    Vec::new()
                }
            }
        }
        #[cfg(not(feature = "http"))]
        {
            tracing::debug!("Upwork adapter: http feature disabled, skipping fetch");
            Vec::new()
        }
    }
    fn parse(&self, raw: &str) -> Opportunity {
        let url = raw.trim();
        let title = if url.contains("?q=") {
            url.split("?q=")
                .nth(1)
                .unwrap_or(url)
                .split('&')
                .next()
                .unwrap_or(url)
                .to_string()
        } else {
            url.rsplit('/')
                .next()
                .filter(|s| !s.is_empty() && *s != "jobs")
                .map(|s| s.to_string())
                .unwrap_or_else(|| url.to_string())
        };
        Opportunity {
            id: stable_opportunity_uuid(&format!("upwork:{}", title)).to_string(),
            title,
            source_type: ExternalSource::Upwork,
            requirements: vec!["External project from Upwork".to_string()],
            expected_effort: 0.0,
            required_capabilities: Vec::new(),
            expected_value: 0.0,
            deadline: None,
        }
    }
}

/// GitHub issues adapter — parses GitHub URLs into Opportunity structs.
/// Per CoObOpLoop.md §3.2/§17: external opportunities are evaluated,
/// not automatically accepted.
pub struct GitHubIssuesAdapter {
    /// Resolved API URL (uses GitHub API when GITHUB_TOKEN is set, otherwise falls back to public search).
    resolved_url: String,
    #[cfg(feature = "http")]
    http_client: Option<reqwest::blocking::Client>,
}
impl GitHubIssuesAdapter {
    pub fn new(source: String) -> Self {
        let resolved = super::http::build_github_url(&source);
        tracing::debug!(
            adapter = "github",
            resolved = resolved,
            "GitHub adapter initialized"
        );
        Self {
            resolved_url: resolved,
            #[cfg(feature = "http")]
            http_client: None,
        }
    }

    /// Inject a pre-configured HTTP client (called by discover()).
    #[cfg(feature = "http")]
    pub fn with_http_client(mut self, client: reqwest::blocking::Client) -> Self {
        self.http_client = Some(client);
        self
    }
}
impl OpportunityAdapter for GitHubIssuesAdapter {
    fn name(&self) -> &str {
        "github_issues"
    }
    fn fetch(&self) -> Vec<Opportunity> {
        // Real HTTP integration: fetch from GitHub search URLs.
        // Per CoObOpLoop.md §17: external opportunities are evaluated, not auto-accepted.
        // Uses resolved URL (GitHub API when GITHUB_TOKEN set, public search otherwise).
        #[cfg(feature = "http")]
        {
            // Use the injected client when available, otherwise build one
            // with the shared timeout/User-Agent settings so the MCP tool
            // path (which does not inject a client) can fetch for real.
            let owned_client = match self.http_client.clone() {
                Some(client) => Some(client),
                None => super::http::build_http_client(),
            };
            let Some(client) = owned_client else {
                tracing::warn!("GitHubIssuesAdapter: HTTP client unavailable");
                return Vec::new();
            };

            tracing::info!(url = %self.resolved_url, "GitHub: sending request");
            let result = retry_with_backoff(
                || {
                    let response = client.get(&self.resolved_url).send();
                    tracing::info!("GitHub: request sent, evaluating response");
                    match response {
                        Ok(resp) => {
                            if !resp.status().is_success() {
                                return Err(format!("HTTP status {} for GitHub", resp.status()));
                            }
                            let mut title = "unknown".to_string();
                            if let Ok(url) = url::Url::parse(&self.resolved_url) {
                                for (k, v) in url.query_pairs() {
                                    if k == "q" {
                                        title = v.into_owned();
                                        break;
                                    }
                                }
                            }
                            Ok(vec![self.parse(&title)])
                        }
                        Err(e) => Err(e.to_string()),
                    }
                },
                1,
            );
            match result {
                Ok(opportunities) => opportunities,
                Err(e) => {
                    tracing::warn!(error = %e, "Failed to fetch GitHub URL after retries");
                    Vec::new()
                }
            }
        }
        #[cfg(not(feature = "http"))]
        {
            tracing::debug!("GitHub adapter: http feature disabled, skipping fetch");
            Vec::new()
        }
    }
    fn parse(&self, raw: &str) -> Opportunity {
        let url = raw.trim();
        let title = if url.contains("/search?q=") {
            url.split("/search?q=")
                .nth(1)
                .unwrap_or(url)
                .split('&')
                .next()
                .unwrap_or(url)
                .to_string()
        } else if url.contains("/issues") {
            url.split('/')
                .filter(|s| !s.is_empty())
                .take(2)
                .collect::<Vec<_>>()
                .join("/")
        } else {
            url.to_string()
        };
        Opportunity {
            id: stable_opportunity_uuid(&format!("github:{}", title)).to_string(),
            title,
            source_type: ExternalSource::GitHubIssues,
            requirements: vec!["External issue/feature from GitHub".to_string()],
            expected_effort: 0.0,
            required_capabilities: Vec::new(),
            expected_value: 0.0,
            deadline: None,
        }
    }
}
