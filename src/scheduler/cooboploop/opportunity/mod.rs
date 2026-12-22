// /src/CoObOpLoop/opportunity/mod.rs
// Module declarations and re-exports for the opportunity sub-module.

mod adapter;
mod http;
mod intake;
mod persistence;
mod types;

// Re-export public types for external consumers.
pub use adapter::{FiverrAdapter, GitHubIssuesAdapter, OpportunityAdapter, UpworkAdapter};
pub use http::{
    adapter_fetch_with_retry, build_github_url, build_http_client, extract_query_param,
    github_token_active, retry_with_backoff,
};
pub use intake::OpportunityIntake;
pub use persistence::OpportunityResultStore;
pub use types::{
    ExternalSource, IntakeDecision, IntakeResult, Opportunity, ResourceAssessment, RiskAssessment,
    ValueAssessment,
};
