//! Strategy tracking for learning feedback (CoObOpLoop.md §15).
//!
//! Extracted from `loop_runner.rs` during the large-file split: this module
//! owns the strategy classification/tracking types (StrategyCategory,
//! StrategyEntry, StrategyTracker) that record reinforced and avoided
//! strategies from learning feedback and power strategy recommendations.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::super::research::{PersistenceTarget, ResearchManager, ResearchTrigger};

/// Category of a strategy, used for organized tracking and filtering.
/// Per CoObOpLoop.md §15: strategies are classified by their domain of application.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StrategyCategory {
    Reasoning,
    Planning,
    ToolUsage,
    MemoryRetrieval,
    Execution,
    Testing,
    Other(String),
}

impl StrategyCategory {
    /// Parse a category from a string hint like "[planning]" or "[reasoning]".
    pub fn from_hint(s: &str) -> Self {
        let lower = s.to_lowercase();
        match lower.as_str() {
            "reasoning" => Self::Reasoning,
            "planning" => Self::Planning,
            "toolusage" | "tool_usage" | "tools" => Self::ToolUsage,
            "memoryretrieval" | "memory_retrieval" | "memory" => Self::MemoryRetrieval,
            "execution" => Self::Execution,
            "testing" => Self::Testing,
            other => Self::Other(other.to_string()),
        }
    }

    /// Return a lowercase string representation for serialization.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Reasoning => "reasoning",
            Self::Planning => "planning",
            Self::ToolUsage => "tool_usage",
            Self::MemoryRetrieval => "memory_retrieval",
            Self::Execution => "execution",
            Self::Testing => "testing",
            Self::Other(s) => s.as_str(),
        }
    }
}

/// A single strategy entry with usage statistics.
/// Per CoObOpLoop.md §15: strategies are tracked with metadata for recommendation.
#[derive(Debug, Clone)]
pub struct StrategyEntry {
    pub strategy: String,
    pub usage_count: u32,
    pub success_count: u32,
    pub last_used: Option<chrono::DateTime<chrono::Utc>>,
    pub category: StrategyCategory,
}

impl StrategyEntry {
    /// Compute the success rate (0.0-1.0), returning 0.0 if never used.
    pub fn success_rate(&self) -> f32 {
        if self.usage_count == 0 {
            0.0
        } else {
            self.success_count as f32 / self.usage_count as f32
        }
    }
}

/// Direction of a refinement instruction.
enum RefinementDirection {
    Reinforce,
    Avoid,
}

/// Strategy tracker: records reinforced and avoided strategies from learning feedback (Section 15).
///
/// Tracks strategy metadata (count, last_used, success_rate) and integrates
/// with the planning engine for strategy-based recommendations.
pub struct StrategyTracker {
    /// Strategies to reinforce, keyed by strategy text.
    reinforced: HashMap<String, StrategyEntry>,
    /// Strategies to avoid, keyed by strategy text.
    avoided: HashMap<String, StrategyEntry>,
    /// Shared research manager that receives MultipleSolutions research
    /// objectives when competing strategies are detected (Fix 5 / spec §11:
    /// research as a first-class objective). None keeps the tracker
    /// standalone: recommendations still work, but no research is raised.
    research_manager: Option<Arc<Mutex<ResearchManager>>>,
}

impl StrategyTracker {
    pub fn new() -> Self {
        Self {
            reinforced: HashMap::new(),
            avoided: HashMap::new(),
            research_manager: None,
        }
    }

    /// Wire the shared research manager that receives the research objectives
    /// raised by competing-strategy detection (Fix 5 / spec §11). Without a
    /// manager the tracker still records and recommends strategies, but
    /// MultipleSolutions research objectives are not raised.
    pub fn set_research_manager(&mut self, manager: Arc<Mutex<ResearchManager>>) {
        self.research_manager = Some(manager);
    }

    /// Fix 5 (spec §11): raise a MultipleSolutions research objective when two
    /// or more distinct reinforced strategies have accumulated for the same
    /// category (domain). Competing solutions for one domain mean the system
    /// has not yet determined which approach works best — exactly what §11
    /// research exists to resolve. ResearchManager dedupes by topic, so
    /// repeat detection is a no-op rather than churn.
    fn emit_multiple_solutions_objectives(&self) {
        let Some(manager) = self.research_manager.as_ref() else {
            return;
        };
        // Group the reinforced (active) strategies by their category/domain.
        let mut by_domain: HashMap<&str, Vec<&str>> = HashMap::new();
        for entry in self.reinforced.values() {
            let domain = entry.category.as_str();
            let key = if domain.is_empty() {
                "unclassified"
            } else {
                domain
            };
            by_domain
                .entry(key)
                .or_default()
                .push(entry.strategy.as_str());
        }
        for (domain, strategies) in by_domain {
            if strategies.len() < 2 {
                continue;
            }
            let topic = format!("multiple-solutions:{}", domain);
            let expected_knowledge = format!(
                "Research needed to select or consolidate among {} distinct reinforced strategies competing in the '{}' domain: {}",
                strategies.len(),
                domain,
                strategies.join("; ")
            );
            let mut guard = match manager.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard.create_objective(
                topic,
                ResearchTrigger::MultipleSolutions,
                PersistenceTarget::Both,
                expected_knowledge,
            );
            tracing::debug!(
                domain = domain,
                competing_strategies = strategies.len(),
                "MultipleSolutions research objective raised for competing strategies"
            );
        }
    }

    /// Add strategy refinements from learning update (Section 15).
    ///
    /// Parses category hints from refinement strings (e.g., "[planning] reinforce: use grep")
    /// and tracks usage counts and success rates in a HashMap keyed by strategy text.
    ///
    /// Format accepted:
    /// - "reinforce: <strategy>" — standard reinforce
    /// - "[<category>] reinforce: <strategy>" — with category hint
    /// - "avoid: <strategy>" — standard avoid
    /// - "[<category>] avoid: <strategy>" — with category hint
    pub fn absorb_refinements(&mut self, refinements: &[String]) {
        for r in refinements {
            let (category_hint, direction, strategy) = Self::parse_refinement(r);
            let now = chrono::Utc::now();
            let map = match direction {
                RefinementDirection::Reinforce => &mut self.reinforced,
                RefinementDirection::Avoid => &mut self.avoided,
            };
            let entry = map
                .entry(strategy.clone())
                .or_insert_with(|| StrategyEntry {
                    strategy: strategy.clone(),
                    usage_count: 0,
                    success_count: 0,
                    last_used: None,
                    category: category_hint,
                });
            entry.usage_count += 1;
            entry.last_used = Some(now);
        }
        // Fix 5: detection point for competing strategies — absorbed
        // refinements may have pushed distinct reinforced strategies past one
        // per category, which raises the MultipleSolutions research objective.
        self.emit_multiple_solutions_objectives();
    }

    /// Parse a refinement string into (category, direction, strategy_text).
    fn parse_refinement(r: &str) -> (StrategyCategory, RefinementDirection, String) {
        let mut direction = RefinementDirection::Reinforce;
        let mut category = StrategyCategory::Other(String::new());
        let mut content = r.trim().to_string();

        // Extract category hint like [planning] or [reasoning]
        if let Some(start) = content.find('[')
            && let Some(end) = content.find(']')
            && end > start
        {
            let hint = content[start + 1..end].trim().to_string();
            category = StrategyCategory::from_hint(&hint);
            content = content[..start].trim().to_string() + content[end + 1..].trim();
        }

        // Determine direction
        if content.starts_with("avoid: ") {
            direction = RefinementDirection::Avoid;
            content = content[7..].trim().to_string();
        } else if content.starts_with("reinforce: ") {
            direction = RefinementDirection::Reinforce;
            content = content[11..].trim().to_string();
        }

        (category, direction, content)
    }

    /// Record the outcome of a strategy execution.
    ///
    /// Increments usage_count and conditionally success_count.
    /// Looks in both reinforced and avoided maps.
    pub fn record_strategy_outcome(&mut self, strategy: &str, success: bool) {
        let now = chrono::Utc::now();
        // Try reinforced first, then avoided
        if let Some(entry) = self.reinforced.get_mut(strategy) {
            entry.usage_count += 1;
            if success {
                entry.success_count += 1;
            }
            entry.last_used = Some(now);
            return;
        }
        if let Some(entry) = self.avoided.get_mut(strategy) {
            entry.usage_count += 1;
            if success {
                entry.success_count += 1;
            }
            entry.last_used = Some(now);
        }
    }

    /// Get top N strategies ranked by success_rate (descending).
    ///
    /// Returns strategies from both reinforced and avoided maps, sorted by
    /// success_rate descending, then by usage_count descending as a tiebreaker.
    pub fn get_recommended_strategies(&self, limit: usize) -> Vec<&StrategyEntry> {
        let mut all: Vec<&StrategyEntry> = self
            .reinforced
            .values()
            .chain(self.avoided.values())
            .collect();
        all.sort_by(|a, b| {
            b.success_rate()
                .partial_cmp(&a.success_rate())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.usage_count.cmp(&a.usage_count))
        });
        all.into_iter().take(limit).collect()
    }

    /// Get strategy recommendations based on context keywords.
    ///
    /// Matches context against strategy text and category, returning
    /// the top matches sorted by success_rate.
    pub fn get_strategy_recommendations(&self, context: &str) -> Vec<String> {
        let context_lower = context.to_lowercase();
        let mut scored: Vec<(f32, String)> = Vec::new();

        for entry in self.reinforced.values() {
            let mut score = 0.0f32;
            // Text match
            if entry.strategy.to_lowercase().contains(&context_lower) {
                score += 1.0;
            }
            // Category match
            if entry.category.as_str() == context_lower {
                score += 0.5;
            }
            if score > 0.0 {
                score += entry.success_rate() * 0.5;
                scored.push((score, entry.strategy.clone()));
            }
        }

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        scored.into_iter().map(|(_, s)| s).collect()
    }

    /// Get the set of all reinforced strategy texts (for backward compatibility).
    pub fn reinforced_strategies(&self) -> Vec<String> {
        self.reinforced
            .values()
            .map(|e| e.strategy.clone())
            .collect()
    }

    /// Get the set of all avoided strategy texts (for backward compatibility).
    pub fn avoided_strategies(&self) -> Vec<String> {
        self.avoided.values().map(|e| e.strategy.clone()).collect()
    }

    /// Get the count of reinforced strategies.
    pub fn reinforced_count(&self) -> usize {
        self.reinforced.len()
    }

    /// Get the count of avoided strategies.
    pub fn avoided_count(&self) -> usize {
        self.avoided.len()
    }
}

impl Default for StrategyTracker {
    fn default() -> Self {
        Self::new()
    }
}
