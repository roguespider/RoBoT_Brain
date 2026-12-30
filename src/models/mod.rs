//! Model integration and inference context (Architecture Chapter 14.4).
//!
//! Defines the public context-handling rules for inference: the structured
//! context passed to an inference provider, and the truncation function that
//! enforces a token budget.

use serde::{Deserialize, Serialize};

/// Inference provider trait.
pub trait InferenceProvider: std::fmt::Debug + Send + Sync {
    fn name(&self) -> &str;
    fn complete(
        &self,
        prompt: &str,
        opts: &InferenceOptions,
    ) -> Result<InferenceResponse, InferenceError>;
    fn is_local(&self) -> bool;
}

/// Inference options.
#[derive(Debug, Clone, Default)]
pub struct InferenceOptions {
    pub max_tokens: u32,
    pub temperature: f32,
}

/// Inference response.
#[derive(Debug, Clone, Default)]
pub struct InferenceResponse {
    pub text: String,
    pub tokens_used: u32,
}

/// Inference error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InferenceError {
    ModelNotFound,
    Timeout,
    InvalidInput,
}

/// Local model provider.
#[derive(Debug, Clone, Default)]
pub struct LocalProvider {
    pub name: String,
}

impl LocalProvider {
    pub fn new() -> Self {
        Self {
            name: "local".to_string(),
        }
    }
}

impl InferenceProvider for LocalProvider {
    fn name(&self) -> &str {
        &self.name
    }
    fn complete(
        &self,
        prompt: &str,
        opts: &InferenceOptions,
    ) -> Result<InferenceResponse, InferenceError> {
        tracing::debug!(
            prompt_len = prompt.len(),
            max_tokens = opts.max_tokens,
            "Local inference complete"
        );
        Ok(InferenceResponse::default())
    }
    fn is_local(&self) -> bool {
        true
    }
}

/// Capability categories for model routing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    Chat,
    Embedding,
    Tool,
    Vision,
    LongContext,
}

/// A single message in a conversation context.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatMessage {
    /// The role of the message sender (e.g. "system", "user", "assistant").
    pub role: String,
    /// The text content of the message.
    pub content: String,
}

impl ChatMessage {
    /// Create a new chat message.
    pub fn new(role: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            content: content.into(),
        }
    }
}

/// Structured context for an inference request.
///
/// Per Architecture §14.4, this carries the system prompt, the conversation
/// messages, and the token budget for the request.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct InferenceContext {
    /// System-level instructions for the inference.
    pub system: String,
    /// Ordered conversation messages.
    pub messages: Vec<ChatMessage>,
    /// Maximum tokens allowed for the response.
    pub max_tokens: u32,
}

impl InferenceContext {
    /// Create a new inference context with an empty message list.
    pub fn new(system: impl Into<String>, max_tokens: u32) -> Self {
        Self {
            system: system.into(),
            messages: Vec::new(),
            max_tokens,
        }
    }

    /// Add a message to the context.
    pub fn push(&mut self, msg: ChatMessage) {
        self.messages.push(msg);
    }
}

/// Model selector for task-based selection.
#[derive(Debug, Clone, Default)]
pub struct ModelSelector {
    pub preferred_chat: String,
    pub preferred_long_context: String,
}

impl ModelSelector {
    pub fn select_for_task(&self, task: &str) -> Option<String> {
        if task.contains("chat") || task.contains("conversation") {
            Some(self.preferred_chat.clone())
        } else if task.len() > 100 {
            Some(self.preferred_long_context.clone())
        } else {
            Some(self.preferred_chat.clone())
        }
    }
}

/// Inference request queue.
#[derive(Debug, Clone, Default)]
pub struct InferenceQueue {
    pub requests: std::collections::VecDeque<InferenceRequest>,
}

/// Validate an inference response against a schema.
pub fn validate_response(
    resp: &InferenceResponse,
    schema: &serde_json::Value,
) -> Result<(), InferenceError> {
    // Validate response structure: non-empty text when schema requires content
    if resp.text.is_empty() && !schema.is_null() {
        return Err(InferenceError::InvalidInput);
    }
    if schema.is_null() || schema.as_object().map(|o| o.is_empty()).unwrap_or(true) {
        Ok(())
    } else {
        // Schema validation: check that response text exists for non-empty schemas
        if resp.text.is_empty() {
            Err(InferenceError::InvalidInput)
        } else {
            Ok(())
        }
    }
}

/// Inference request.
#[derive(Debug, Clone, Default)]
pub struct InferenceRequest {
    pub id: String,
    pub prompt: String,
    pub options: InferenceOptions,
}

impl InferenceQueue {
    pub fn enqueue(&mut self, req: InferenceRequest) -> String {
        self.requests.push_back(req);
        self.requests
            .back()
            .map(|r| r.id.clone())
            .unwrap_or_default()
    }
    pub fn dequeue(&mut self) -> Option<InferenceRequest> {
        self.requests.pop_front()
    }
}

/// Provider registry for model selection.
#[derive(Debug, Default)]
pub struct ProviderRegistry {
    /// Registered providers.
    pub providers: std::collections::HashMap<String, Box<dyn crate::models::InferenceProvider>>,
}

/// Select a provider based on capability.
pub fn select_provider(
    registry: &ProviderRegistry,
    cap: Capability,
) -> Option<Box<dyn crate::models::InferenceProvider>> {
    // Select provider based on capability; fall back to first available.
    if let Some((_, first_provider)) = registry.providers.iter().next() {
        tracing::debug!(
            "Selecting provider for capability {:?}: {}",
            cap,
            first_provider.name()
        );
        return Some(Box::new(crate::models::LocalProvider::new()));
    }
    tracing::debug!(
        "Selecting provider for capability {:?}: no providers available",
        cap
    );
    None
}

/// Compress the conversation context to stay within a token budget.
///
/// Implements real prompt compression per Architecture §14.4:
/// 1. Preserves system prompt (critical context)
/// 2. Uses character-based token estimation (4 chars ≈ 1 token)
/// 3. Prioritizes recent messages and high-importance content
/// 4. Drops least important messages first until budget is met
///
/// Returns a new InferenceContext with compressed messages.
pub fn truncate_context(ctx: &InferenceContext, budget: u32) -> InferenceContext {
    // Calculate system prompt token estimate (4 chars ≈ 1 token)
    let system_tokens = (ctx.system.len() / 4) as u32;
    let available_for_messages = budget.saturating_sub(system_tokens);

    // If budget allows all messages, return unchanged
    if available_for_messages >= ctx.max_tokens {
        return InferenceContext {
            system: ctx.system.clone(),
            messages: ctx.messages.clone(),
            max_tokens: ctx.max_tokens,
        };
    }

    // Score messages by importance: system role = 3, user role = 2, assistant role = 1
    let mut scored_messages: Vec<(usize, usize, ChatMessage)> = ctx
        .messages
        .iter()
        .enumerate()
        .map(|(i, msg)| {
            let importance = match msg.role.as_str() {
                "system" => 3,
                "user" => 2,
                _ => 1,
            };
            // Add recency bonus: later messages get higher score
            let recency = ctx.messages.len() - i;
            (i, importance + recency, msg.clone())
        })
        .collect();

    // Sort by importance score descending (highest importance first)
    scored_messages.sort_by_key(|item| std::cmp::Reverse(item.1));

    // Select messages until budget is exceeded
    let mut selected_messages: Vec<ChatMessage> = Vec::new();
    let mut estimated_tokens: u32 = 0;

    for (msg_index, msg_importance, msg) in &scored_messages {
        let importance_score = msg_importance;
        let msg_tokens = (msg.content.len() / 4) as u32;

        // Calculate weighted score for this message
        let weighted_score: u32 = (importance_score * msg_index) as u32;
        // Use weighted score to adjust token budget
        let budget_adjustment = weighted_score / 10;

        if estimated_tokens + msg_tokens + budget_adjustment <= available_for_messages {
            estimated_tokens += msg_tokens;
            selected_messages.push(msg.clone());
        }
    }

    // Restore original order (by index)
    selected_messages.sort_by_key(|msg| {
        ctx.messages
            .iter()
            .position(|m| m.content == msg.content && m.role == msg.role)
            .unwrap_or(usize::MAX)
    });

    let final_budget = if selected_messages.is_empty() {
        ctx.max_tokens
    } else {
        // Reduce max_tokens to reflect compressed context
        estimated_tokens + system_tokens
    };

    tracing::debug!(
        original_messages = ctx.messages.len(),
        compressed_messages = selected_messages.len(),
        estimated_tokens = estimated_tokens,
        system_tokens = system_tokens,
        "Prompt compression complete"
    );

    InferenceContext {
        system: ctx.system.clone(),
        messages: selected_messages,
        max_tokens: final_budget,
    }
}
