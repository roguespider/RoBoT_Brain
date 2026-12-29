//! External opportunity source provider (§3.2).
//!
//! Queries KnowledgeStore to avoid duplicating already-processed external opportunities.
//! Adapters perform live HTTP fetching with retry/backoff and rate limiting.
//! discover() skips opportunities whose ids are already marked in the
//! KnowledgeStore and records a marker (tag "external_opportunity_processed")
//! for each processed opportunity; opportunity ids are deterministic UUIDs
//! derived from source+title.
//! See architecture spec §17 for adapter requirements.
//!
//! Features:
//! - Rate limiting: 500ms delay between adapter requests to avoid IP bans
//! - GitHub API authentication: uses GITHUB_TOKEN env var for authenticated API
//! - HTTP client: reqwest::blocking::Client with connect timeout 5s, read timeout 10s
//! - Backoff retry: 1 retry with 1s delay on failure (fast-fail: discovery
//!   runs inside cognitive cycles that share the MCP request loop)
//! - Total discovery pass is additionally capped by a 12s time budget
//!   (ObjectiveSourceRegistry::discover_all)

use super::super::opportunity::{
    FiverrAdapter, GitHubIssuesAdapter, Opportunity, OpportunityAdapter, OpportunityIntake,
    UpworkAdapter,
};
use super::super::queue::{AgentGoal, GoalStatus};
use super::types::{ExternalSource, ObjectiveSource};
use crate::knowledge::KnowledgeItem;
use crate::knowledge::types::{KnowledgeSource, KnowledgeType};
use std::sync::Arc;
#[cfg(feature = "http")]
use std::thread;
#[cfg(feature = "http")]
use std::time::Duration;

/// External opportunity source provider (§3.2).
#[derive(Default)]
pub struct ExternalOpportunitySource {
    /// Optional reference to knowledge store to check for existing opportunity processing.
    pub knowledge_store: Option<Arc<crate::knowledge::store::KnowledgeStore>>,
    /// Shared capability registry for intake compatibility checks (Fix 18a).
    pub capability_registry:
        Option<Arc<std::sync::Mutex<crate::scheduler::cooboploop::capability::CapabilityRegistry>>>,
    /// Shared objective queue used for dependency/compatibility awareness (Fix 18i).
    pub objective_queue:
        Option<Arc<std::sync::Mutex<crate::scheduler::cooboploop::queue::ObjectiveQueue>>>,
}

impl ExternalOpportunitySource {
    /// Create a new ExternalOpportunitySource with empty store references.
    /// Stores can be populated later via `with_knowledge_store()`.
    pub fn new() -> Self {
        Self {
            knowledge_store: None,
            capability_registry: None,
            objective_queue: None,
        }
    }

    /// Inject the shared capability registry for intake compatibility checks (Fix 18a).
    pub fn with_capability_registry(
        mut self,
        registry: Arc<
            std::sync::Mutex<crate::scheduler::cooboploop::capability::CapabilityRegistry>,
        >,
    ) -> Self {
        self.capability_registry = Some(registry);
        self
    }

    /// Inject a reference to the knowledge store for deduplication.
    pub fn with_knowledge_store(
        mut self,
        knowledge_store: Arc<crate::knowledge::store::KnowledgeStore>,
    ) -> Self {
        self.knowledge_store = Some(knowledge_store);
        self
    }

    /// Inject the shared objective queue so intake can derive dependencies and
    /// compatibility against current objectives (Fix 18i / §3.2).
    pub fn with_objective_queue(
        mut self,
        objective_queue: Arc<std::sync::Mutex<crate::scheduler::cooboploop::queue::ObjectiveQueue>>,
    ) -> Self {
        self.objective_queue = Some(objective_queue);
        self
    }

    /// Snapshot the current queued goals (Fix 18i): used as the
    /// "current objectives" reference for dependency derivation and the
    /// compatibility score. Empty when no queue is wired.
    fn current_queue_snapshot(&self) -> Vec<AgentGoal> {
        match &self.objective_queue {
            Some(queue_arc) => {
                let guard = queue_arc.lock().unwrap_or_else(|p| p.into_inner());
                guard.iter().cloned().collect()
            }
            None => Vec::new(),
        }
    }

    /// Process one external opportunity through the intake pipeline (§17).
    /// Opportunities whose ids are already marked processed (present in
    /// `processed_ids`) are skipped; otherwise the full evaluation runs and
    /// the dedup marker is recorded via `mark_processed`.
    fn process_opportunity(
        &self,
        opportunity: &Opportunity,
        current_goals: &[AgentGoal],
        processed_ids: &std::collections::HashSet<String>,
    ) -> Option<AgentGoal> {
        if processed_ids.contains(&opportunity.id) {
            tracing::debug!(
                opportunity_id = %opportunity.id,
                "Skipping external opportunity: already processed"
            );
            return None;
        }
        // Fix 18a: Use the shared capability registry when available.
        let fallback_reg = crate::scheduler::cooboploop::capability::CapabilityRegistry::new();
        let cap_reg = self
            .capability_registry
            .as_ref()
            .map(|arc| arc.lock().unwrap_or_else(|p| p.into_inner()));
        let cap_ref: &crate::scheduler::cooboploop::capability::CapabilityRegistry =
            cap_reg.as_deref().unwrap_or(&fallback_reg);
        let result = OpportunityIntake::new().process(opportunity, cap_ref, current_goals);
        self.mark_processed(opportunity);
        OpportunityIntake::intake_result_to_goal(&result, current_goals)
    }

    /// Record a dedup marker for a processed opportunity (tag
    /// "external_opportunity_processed") so later discovery cycles skip it.
    /// Confidence is deliberately low (0.1) so dedup markers are pruned first
    /// under store pressure (graceful degradation) and never qualify as
    /// mature knowledge.
    fn mark_processed(&self, opportunity: &Opportunity) {
        if let Some(knowledge_store) = &self.knowledge_store {
            let marker = KnowledgeItem::new(
                opportunity.id.clone(),
                KnowledgeType::Fact,
                format!(
                    "External opportunity processed by intake: {} (id {})",
                    opportunity.title, opportunity.id
                ),
                0.1,
                KnowledgeSource::Tool,
                vec!["external_opportunity_processed".to_string()],
            );
            knowledge_store.add(marker);
        }
    }
}

impl super::ObjectiveSourceProvider for ExternalOpportunitySource {
    /// Fix 18a/18i: retain the injected shared references via the builder
    /// setters so every parameter is actively used (no ignored values).
    fn inject_shared_refs(
        &mut self,
        capability_registry: Option<
            Arc<std::sync::Mutex<crate::scheduler::cooboploop::capability::CapabilityRegistry>>,
        >,
        knowledge_store: Option<Arc<crate::knowledge::store::KnowledgeStore>>,
        objective_queue: Option<
            Arc<std::sync::Mutex<crate::scheduler::cooboploop::queue::ObjectiveQueue>>,
        >,
    ) {
        if let Some(registry) = capability_registry {
            let current = std::mem::replace(self, Self::new());
            *self = current.with_capability_registry(registry);
        }
        if let Some(store) = knowledge_store {
            let current = std::mem::replace(self, Self::new());
            *self = current.with_knowledge_store(store);
        }
        if let Some(queue) = objective_queue {
            let current = std::mem::replace(self, Self::new());
            *self = current.with_objective_queue(queue);
        }
    }

    fn source_type(&self) -> ObjectiveSource {
        ObjectiveSource::ExternalOpportunity
    }

    /// Wired external opportunity discovery (§3.2 / T-COO-40).
    /// Uses live HTTP adapters (Fiverr, Upwork, GitHub) to fetch opportunities.
    /// Queries KnowledgeStore to avoid duplicating already-processed external opportunities.
    /// Per CoObOpLoop.md §3: only genuinely detected objectives SHALL enter the queue.
    ///
    /// Rate limiting: 500ms delay between adapter requests to avoid IP bans.
    /// HTTP client: reqwest::blocking::Client with connect timeout 10s, read timeout 30s,
    /// and User-Agent "RoBoT-Brain/1.0".
    /// GitHub authentication: when GITHUB_TOKEN env var is set, uses the GitHub API
    /// (https://api.github.com/search/issues?q=...) instead of the public search URL.
    fn discover(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<AgentGoal>> + Send + '_>> {
        // The discovery body is synchronous (blocking HTTP adapters with
        // rate-limit sleeps); wrapping it in a boxed future keeps the
        // provider on the async trait surface without any blocking bridge.
        Box::pin(async move {
            let mut goals: Vec<AgentGoal> = Vec::new();
            // Fix 18i: snapshot current objectives once so intake can derive
            // dependencies and compatibility against real queue state (§3.2).
            let current_goals = self.current_queue_snapshot();

            // Deduplication (§17): collect the ids of opportunities already marked
            // processed in the KnowledgeStore so this cycle skips them instead of
            // duplicating goal rows. Built once before the adapter loops.
            let mut processed_ids: std::collections::HashSet<String> =
                std::collections::HashSet::new();
            if let Some(knowledge_store) = &self.knowledge_store {
                for item in knowledge_store.get_all() {
                    if item
                        .tags
                        .iter()
                        .any(|tag| tag == "external_opportunity_processed")
                    {
                        processed_ids.insert(item.id.to_string());
                    }
                }
            }

            // Build the shared HTTP client with proper timeouts and User-Agent.
            #[cfg(feature = "http")]
            let client = {
                match crate::scheduler::cooboploop::opportunity::build_http_client() {
                    Some(c) => {
                        tracing::info!(
                            connect_timeout_ms = 5000,
                            read_timeout_ms = 10000,
                            user_agent = "RoBoT-Brain/1.0",
                            "HTTP client initialized for external opportunity discovery"
                        );
                        c
                    }
                    None => {
                        tracing::warn!("Failed to build HTTP client, skipping external discovery");
                        return goals;
                    }
                }
            };

            // Check if GITHUB_TOKEN is configured and log it
            #[cfg(feature = "http")]
            {
                match std::env::var("GITHUB_TOKEN") {
                    Ok(token) if !token.is_empty() => {
                        let prefix_len = 4.min(token.len());
                        let suffix_start = token.len().saturating_sub(4);
                        let masked =
                            format!("{}...{}", &token[..prefix_len], &token[suffix_start..]);
                        tracing::info!(
                            github_token_set = true,
                            masked_token = %masked,
                            "GitHub API authentication enabled for opportunity discovery"
                        );
                    }
                    Ok(_) => {
                        tracing::debug!("GITHUB_TOKEN is empty, using public GitHub search");
                    }
                    Err(_) => {
                        tracing::debug!("GITHUB_TOKEN not set, using public GitHub search");
                    }
                }
            }

            #[cfg(feature = "http")]
            {
                let adapters: Vec<Box<dyn OpportunityAdapter>> = vec![
                    Box::new(
                        FiverrAdapter::new(
                            "https://www.fiverr.com/search/gigs?query=development".to_string(),
                        )
                        .with_http_client(client.clone()),
                    ),
                    Box::new(
                        UpworkAdapter::new(
                            "https://www.upwork.com/jobs/search?q=development".to_string(),
                        )
                        .with_http_client(client.clone()),
                    ),
                    Box::new(
                        GitHubIssuesAdapter::new(
                            "https://github.com/search?q=bug&type=Issues".to_string(),
                        )
                        .with_http_client(client.clone()),
                    ),
                ];

                let delay = Duration::from_millis(500);

                for adapter in adapters {
                    let fetch_started = std::time::Instant::now();
                    tracing::info!(adapter = adapter.name(), "Fetching external opportunity");
                    let opportunities = adapter.fetch();
                    tracing::info!(
                        adapter = adapter.name(),
                        count = opportunities.len(),
                        elapsed_ms = fetch_started.elapsed().as_millis(),
                        "External opportunity fetch completed"
                    );
                    for opportunity in opportunities {
                        if let Some(goal) =
                            self.process_opportunity(&opportunity, &current_goals, &processed_ids)
                        {
                            goals.push(goal);
                        }
                    }
                    // Rate limiting: delay between adapter requests to avoid IP bans
                    tracing::debug!(
                        delay_ms = delay.as_millis(),
                        "Rate limit delay between adapters"
                    );
                    thread::sleep(delay);
                }
            }
            #[cfg(not(feature = "http"))]
            {
                let adapters: Vec<Box<dyn OpportunityAdapter>> = vec![
                    Box::new(FiverrAdapter::new(
                        "https://www.fiverr.com/search/gigs?query=development".to_string(),
                    )),
                    Box::new(UpworkAdapter::new(
                        "https://www.upwork.com/jobs/search?q=development".to_string(),
                    )),
                    Box::new(GitHubIssuesAdapter::new(
                        "https://github.com/search?q=bug&type=Issues".to_string(),
                    )),
                ];

                for adapter in adapters {
                    for opportunity in adapter.fetch() {
                        if let Some(goal) =
                            self.process_opportunity(&opportunity, &current_goals, &processed_ids)
                        {
                            goals.push(goal);
                        }
                    }
                }
            }

            // No live feeds returned data: return empty rather than a fabricated
            // placeholder (CoObOpLoop.md §3: only genuinely detected objectives
            // SHALL enter the queue).
            goals
        })
    }

    fn name(&self) -> &str {
        "external"
    }
}

impl ExternalOpportunitySource {
    pub fn sample_goal(detail: ExternalSource, title: &str) -> AgentGoal {
        AgentGoal {
            id: uuid::Uuid::new_v4().to_string(),
            title: title.to_string(),
            description: format!("External goal: {:?}", detail),
            status: GoalStatus::Discovered,
            priority: 0.5,
            source: ObjectiveSource::ExternalOpportunity,
            expected_value: 1.0,
            risk: 0.5,
            learning_value: 0.0,
            required_capabilities: Vec::new(),
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            ..Default::default()
        }
    }
}
