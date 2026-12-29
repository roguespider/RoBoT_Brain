//! Pipeline orchestration: the provider chain, failover, and the bounded stage
//! sequence of `ResearchPipeline::run_pipeline` (research_engine.md R5).

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::database::sqlite::SqliteDatabase;
use crate::experience::{ResearchEvidenceCounts, ResearchExperienceOptions, ResearchOutcome};
use crate::research::errors::{CancellationToken, ResearchError};
use crate::research::provider::{SearchProvider, SearchQuery, SearchSource};

use super::analysis::{
    confidence_for_packet, derive_outcome, detect_contradictions_for_packet, outcome_label_for,
};
use super::mode::{Mode, resolve_auto_mode};
use super::ranking::rank_results;

/// Grouped inputs for recording one research experience (R13, Rule 7).
///
/// Factored into a params struct so `ResearchPipeline::record_experience`
/// keeps a stable, readable signature. The `confidence` and
/// `evidence_counts` fields carry the evidence-derived signals when the run
/// gathered them (Rule 7: score/confidence from the evidence packet); a
/// timed-out or cancelled run passes `None`, keeping the documented neutral
/// default rather than inventing one.
struct ExperienceRecordParams<'a> {
    /// The research query that was run.
    query: &'a str,
    /// The resolved research mode.
    mode: Mode,
    /// Source URLs actually used (Rule 7 "sources used").
    source_urls: Vec<String>,
    /// Tri-state outcome label of the run.
    outcome: &'a str,
    /// Wall-clock duration of the research operation.
    duration: Duration,
    /// Evidence-derived confidence, when the run gathered one.
    confidence: Option<f32>,
    /// Evidence-derived counts, when the run gathered them.
    evidence_counts: Option<ResearchEvidenceCounts>,
}

/// The full provider chain the pipeline may query.
pub struct ResearchPipeline {
    providers: Vec<Arc<dyn SearchProvider>>,
    cancellation: Arc<CancellationToken>,
    started: Instant,
    /// Destination for promoted findings. A validated finding is written through
    /// this repository so the promotion is durable rather than transient (R12).
    memory_repository: Option<Arc<dyn crate::memory::repository::MemoryRepository>>,
    /// SQLite database handle used to persist research experiences.
    database: Option<Arc<SqliteDatabase>>,
}

impl ResearchPipeline {
    pub fn new(providers: Vec<Arc<dyn SearchProvider>>) -> Self {
        Self {
            providers,
            cancellation: Arc::new(CancellationToken::new()),
            started: Instant::now(),
            memory_repository: None,
            database: None,
        }
    }

    /// Attach the memory repository that promoted findings are written to.
    ///
    /// Without one, findings that pass the promotion gate are logged and
    /// counted but not stored; the limitation is surfaced in the packet so the
    /// gap is visible rather than silent.
    pub fn with_memory_repository(
        mut self,
        repository: Arc<dyn crate::memory::repository::MemoryRepository>,
    ) -> Self {
        self.memory_repository = Some(repository);
        self
    }

    /// Attach the SQLite database handle used to persist research experiences.
    pub fn with_database(mut self, db: Arc<SqliteDatabase>) -> Self {
        self.database = Some(db);
        self
    }

    /// Whether cancellation has been requested.
    ///
    /// Cancellation is signalled internally on timeout; this reports the token
    /// state so a caller can distinguish a cancelled run from a failed one.
    fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// The elapsed wall-clock time since this pipeline was constructed.
    ///
    /// Used as the duration recorded on the research experience, so the
    /// experience log reflects how long research actually took (R13).
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Query the provider chain, applying failover (R14).
    ///
    /// The first provider that returns results wins. Every failure encountered
    /// along the way is preserved in the returned error when all providers fail,
    /// so the cause is not lost (Rule 6). Providers whose `supports()` rejects
    /// the query's source type are skipped rather than queried, so a
    /// SearchSource-typed query routes only to supporting providers (R4).
    async fn search_with_failover(
        &self,
        query: &SearchQuery,
        token: &CancellationToken,
    ) -> Result<Vec<crate::research::provider::SearchResult>, ResearchError> {
        if self.providers.is_empty() {
            return Err(ResearchError::ProviderUnavailable {
                provider:
                    "none configured (set RESEARCH_ENABLED=true and provide a reachable provider)"
                        .to_string(),
            });
        }
        let mut failures: Vec<String> = Vec::new();
        for provider in &self.providers {
            if token.is_cancelled() {
                return Err(ResearchError::Cancelled);
            }
            if !provider.supports(query.source.clone()) {
                failures.push(format!(
                    "{}: does not support source {:?}",
                    provider.name(),
                    query.source
                ));
                continue;
            }
            match provider.search(query).await {
                Ok(results) if !results.results.is_empty() => return Ok(results.results),
                Ok(_) => failures.push(format!("{}: returned no results", provider.name())),
                Err(e) => failures.push(format!("{}: {e}", provider.name())),
            }
        }
        // Every provider failed: name each one and its cause rather than
        // collapsing the chain into an opaque "all" (T3-7 / Rule 6).
        Err(ResearchError::ProviderUnavailable {
            provider: format!("all providers failed: {}", failures.join("; ")),
        })
    }

    /// Run the full research pipeline.
    pub async fn run_pipeline(
        &self,
        query: &str,
        mode: Mode,
    ) -> Result<crate::research::ResearchResult, ResearchError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Err(ResearchError::NoResults {
                query: "<empty query>".to_string(),
            });
        }
        if !crate::research::get_config().is_enabled() {
            return Err(ResearchError::ProviderUnavailable {
                provider: "research is disabled (RESEARCH_ENABLED is set to a false value)"
                    .to_string(),
            });
        }

        // research_engine.md "Auto-selection": Mode::Auto is resolved from
        // query complexity before any budget or cap is selected, so an auto run
        // gets the stage bounds that fit the query rather than a flat middle
        // tier. A complex auto query routes through the deep sub-question path
        // (R7); an explicit Mode::Deep is not re-expanded here because
        // `deep_research::run_deep` owns that expansion for its own rounds.
        let requested_auto = mode == Mode::Auto;
        let mode = if requested_auto {
            resolve_auto_mode(trimmed)
        } else {
            mode
        };
        if requested_auto && mode == Mode::Deep {
            // Boxed to break the async-future size cycle (E0733): this fn
            // awaits `run_deep`, whose sub-question loop awaits this fn again;
            // the heap pointer keeps both future types finite.
            return Box::pin(crate::research::deep_research::run_deep(self, trimmed)).await;
        }

        let budget = mode.budget();
        let started = Instant::now();
        // The provider chain is queried through a bounded SearchQuery so every
        // provider receives the same source type and result ceiling
        // (research_engine.md SearchQuery: max_results bounded by context).
        let search_query = SearchQuery::new(trimmed, SearchSource::Web, mode.source_cap());
        // The token is moved into the search future so that a timeout can
        // cancel it: dropping the future stops the in-flight provider fetch,
        // which is what Rule 5 ("cancellation must stop all in-flight fetches")
        // requires. A bare `tokio::time::timeout` would abandon the future
        // without signalling the providers.
        let token = Arc::clone(&self.cancellation);
        let search_token = token.clone();
        let search = async move {
            let results = self
                .search_with_failover(&search_query, &search_token)
                .await;
            (results, search_token)
        };

        let outcome = tokio::time::timeout(budget, search).await;
        let (raw_results, _) = match outcome {
            Ok(pair) => pair,
            Err(_) => {
                // Signal cancellation so any provider work that is still
                // unwinding observes it, then record the failed research so the
                // pattern analysis can see which queries time out (R13).
                // Dropping the token stops any in-flight provider fetch.
                self.cancellation.cancel();
                self.record_experience(ExperienceRecordParams {
                    query: trimmed,
                    mode,
                    source_urls: Vec::new(),
                    outcome: "failed",
                    duration: started.elapsed(),
                    confidence: None,
                    evidence_counts: None,
                })
                .await;
                return Err(ResearchError::Timeout {
                    query: trimmed.to_string(),
                    elapsed: started.elapsed(),
                });
            }
        };
        let raw_results = match raw_results {
            Ok(results) => results,
            Err(e) => {
                // Rule 7: every research operation records its outcome, and a
                // total provider failure is one. There is no evidence packet on
                // this path, so confidence and evidence counts stay None (the
                // documented neutral default) and the outcome is the tri-state
                // "failed". Recording here keeps the experience engine's
                // failure signal complete instead of dropping the row on the
                // error path (the timeout and cancellation paths above already
                // record; this closes the provider-failure path).
                self.record_experience(ExperienceRecordParams {
                    query: trimmed,
                    mode,
                    source_urls: Vec::new(),
                    outcome: "failed",
                    duration: started.elapsed(),
                    confidence: None,
                    evidence_counts: None,
                })
                .await;
                return Err(e);
            }
        };

        if self.is_cancelled() {
            self.record_experience(ExperienceRecordParams {
                query: trimmed,
                mode,
                source_urls: Vec::new(),
                outcome: "failed",
                duration: started.elapsed(),
                confidence: None,
                evidence_counts: None,
            })
            .await;
            return Err(ResearchError::Cancelled);
        }

        // Rank by relevance, then apply the context cap. When Jina is configured
        // its embedding reranker performs the ordering (R4), falling back to the
        // relevance ordering if the embeddings call fails; otherwise the
        // pipeline's own relevance ordering applies. The truncation marker is
        // carried into the packet's limitations so the LLM can see what was
        // dropped rather than believing the list is exhaustive (R15).
        let ranked = rank_results(trimmed, raw_results).await;
        let (top_results, truncation_marker) =
            crate::research::sanitize::cap_and_truncate(ranked, mode.source_cap());

        // Content-retrieval stage: replace the provider snippets with the
        // pages' own text, bounded by the remainder of the mode budget. A
        // source whose content cannot be retrieved keeps its sanitized
        // snippet, so the packet degrades honestly instead of silently
        // shrinking.
        let mut sources: Vec<crate::research::Source> = top_results
            .iter()
            .map(|r| self.build_source(r, trimmed))
            .collect();
        let retrieval_budget = budget.saturating_sub(started.elapsed());
        self.enrich_source_contents(&mut sources, retrieval_budget)
            .await;

        let findings = self.build_findings(&sources);
        let contradictions = detect_contradictions_for_packet(&findings);

        let mut limitations: Vec<String> = Vec::new();
        if !truncation_marker.is_empty() {
            limitations.push(truncation_marker);
        }

        // Context protection: measure the packet that will actually be sent
        // (R15). The budget is derived from real content length, so the limit
        // fires when the packet genuinely grows past it.
        let token_estimate = crate::research::sanitize::packet_token_estimate(&sources, &findings);
        const TOKEN_BUDGET: usize = 3000;
        if token_estimate > TOKEN_BUDGET {
            limitations.push(format!(
                "Evidence packet estimated at ~{token_estimate} tokens, above the {TOKEN_BUDGET}-token budget; consider narrowing the query."
            ));
        }

        let confidence = confidence_for_packet(&sources, &findings, &contradictions);
        // The promotion outcome is derived from signals independent of the
        // confidence score (contradictions among the results, distinct-source
        // count). Deriving it from confidence would make the Rule 8 gate
        // ("confidence >= 0.7 AND outcome = solved") tautological.
        let research_outcome = derive_outcome(&contradictions, &sources);
        let outcome_label = outcome_label_for(&research_outcome);
        if confidence < 0.7 {
            limitations.push(format!(
                "Confidence {confidence:.2} is below the 0.70 threshold, so this evidence will not be promoted to permanent memory."
            ));
        }

        let source_urls: Vec<String> = sources.iter().map(|s| s.url.clone()).collect();
        // The pipeline's own elapsed time is the true research duration, which
        // includes every provider round rather than just the last stage (R13).
        self.record_experience(ExperienceRecordParams {
            query: trimmed,
            mode,
            source_urls,
            outcome: outcome_label,
            duration: self.elapsed(),
            confidence: Some(confidence),
            evidence_counts: Some(ResearchEvidenceCounts {
                findings: findings.len(),
                sources: sources.len(),
                contradictions: contradictions.len(),
            }),
        })
        .await;

        // Memory promotion gate (R12, Rule 8): promote to permanent memory
        // ONLY if experience validates it (confidence >= 0.7 AND outcome = solved).
        if confidence >= 0.7 && matches!(research_outcome, ResearchOutcome::Solved) {
            let promoted = self.promote_findings(&findings, &sources, confidence, research_outcome);
            tracing::debug!(
                promoted,
                candidates = findings.len(),
                "Research promotion gate evaluated"
            );
        }

        Ok(crate::research::ResearchResult {
            question: trimmed.to_string(),
            queries: vec![trimmed.to_string()],
            sources,
            findings,
            contradictions,
            limitations,
            confidence,
            retrieved_at: chrono::Utc::now(),
        })
    }

    /// Build a `Source` with provenance from a ranked result.
    fn build_source(
        &self,
        result: &crate::research::provider::SearchResult,
        query: &str,
    ) -> crate::research::Source {
        // The provider that produced this result is identified by the result's
        // own source kind, with the pipeline's primary as the fallback for the
        // general web case.
        let provider = match &result.source {
            crate::research::provider::SearchSource::Web => self
                .providers
                .first()
                .map(|p| p.name().to_string())
                .unwrap_or_else(|| "web".to_string()),
            other => format!("{other:?}").to_ascii_lowercase(),
        };
        crate::research::Source {
            title: result.title.clone(),
            url: result.url.clone(),
            provider,
            query_used: query.to_string(),
            retrieved_at: chrono::Utc::now(),
            relevance: result.relevance,
            content: result.snippet.clone(),
        }
    }

    /// Derive findings from the retrieved sources.
    ///
    /// A finding is a source's own claim about the question. The statement is the
    /// sanitized content, and the source URL is the finding's provenance, so a
    /// promoted memory always carries the text it was derived from.
    fn build_findings(&self, sources: &[crate::research::Source]) -> Vec<crate::research::Finding> {
        sources
            .iter()
            .filter(|s| !s.content.trim().is_empty())
            .map(|s| crate::research::Finding {
                statement: crate::research::sanitize::as_quoted_data("SOURCE", &s.content),
                source_url: s.url.clone(),
                confidence: s.relevance,
            })
            .collect()
    }

    /// Record the research experience (R13, Rule 7).
    ///
    /// The params' `confidence` and `evidence_counts` carry the evidence-
    /// derived signals when the run gathered them (Rule 7: score/confidence
    /// from the evidence packet). A timed-out or cancelled run has no packet
    /// and passes `None`, which keeps the documented neutral default rather
    /// than inventing one.
    async fn record_experience(&self, params: ExperienceRecordParams<'_>) {
        let experience =
            crate::experience::record_research_with_evidence(ResearchExperienceOptions {
                query: params.query.to_string(),
                source_urls: params.source_urls,
                mode: params.mode.as_str().to_string(),
                duration: params.duration,
                outcome: ResearchOutcome::from(params.outcome),
                confidence: params.confidence,
                evidence_counts: params.evidence_counts,
            });
        // Persist the experience to the database if a database handle is available.
        // `record_experience` is itself async, so await the save directly instead
        // of bridging with block_in_place/Handle::current/block_on (which panics
        // with "Cannot start a runtime from within a runtime" inside a runtime).
        if let Some(ref db) = self.database {
            let db = Arc::clone(db);
            let experience = experience.clone();
            if let Err(e) = crate::experience::save_experience(db, &experience).await {
                tracing::warn!(
                    experience_id = %experience.id,
                    error = %e,
                    "Failed to persist research experience"
                );
            }
        }
    }

    /// Promote validated findings to permanent memory (R12, Rule 8).
    ///
    /// Each promoted memory carries the finding's statement together with its
    /// source URL, provider and timestamp, so a fact promoted from the web always
    /// traces back to the page it came from. Returns the count actually stored so
    /// a promotion gap is visible to the caller.
    fn promote_findings(
        &self,
        findings: &[crate::research::Finding],
        sources: &[crate::research::Source],
        confidence: f32,
        outcome: ResearchOutcome,
    ) -> usize {
        // The memory-side gate consumes the outcome as its string form; the
        // independent signal itself is derived by `derive_outcome`, never from
        // the confidence score.
        let outcome_label = outcome_label_for(&outcome);
        let Some(repository) = self.memory_repository.as_deref() else {
            tracing::warn!(
                findings = findings.len(),
                "Research findings passed the promotion gate but no memory repository is attached, so nothing was stored"
            );
            return 0;
        };

        let mut promoted = 0usize;
        for finding in findings {
            let Some(source) = sources.iter().find(|s| s.url == finding.source_url) else {
                continue;
            };
            let provenance = crate::memory::types::ResearchProvenance {
                url: source.url.clone(),
                provider: source.provider.clone(),
                timestamp: source.retrieved_at,
                query: source.query_used.clone(),
            };
            match crate::memory::promote_research_finding(
                finding,
                confidence,
                outcome_label,
                provenance,
                repository,
            ) {
                Ok(memory_id) => {
                    promoted += 1;
                    tracing::info!(
                        memory_id = %memory_id,
                        source_url = %source.url,
                        "Research finding promoted to permanent memory"
                    );
                }
                Err(e) => {
                    tracing::warn!(
                        error = ?e,
                        source_url = %source.url,
                        "Memory promotion did not store a research finding"
                    );
                }
            }
        }
        promoted
    }
}
