//! Conversation types — enums, structs, and value objects.
//!
//! All type definitions for the conversation engine, autonomous
//! conversation subsystem, and turn lifecycle.

// ============================================================================
// CORE TYPES (ConversationEngine)
// ============================================================================

/// A conversation identity combining session and correlation.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ConversationIdentity {
    /// Conversation identifier.
    pub conversation_id: String,
    /// Session identifier.
    pub session_id: String,
    /// Correlation identifier for tracing.
    pub correlation_id: String,
}

impl ConversationIdentity {
    /// Create a new conversation identity.
    pub fn new(conversation_id: &str, session_id: &str) -> Self {
        Self {
            conversation_id: conversation_id.to_string(),
            session_id: session_id.to_string(),
            correlation_id: uuid::Uuid::new_v4().to_string(),
        }
    }
}

/// Conversation state tracking the lifecycle of an interaction.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ConversationState {
    /// Interaction received.
    Received,
    /// Intent being analyzed.
    Analyzing,
    /// Context being assembled.
    AssemblingContext,
    /// Cognitive cycle in progress.
    Processing,
    /// Response being constructed.
    Responding,
    /// Interaction completed.
    Completed,
    /// Interaction suspended.
    Suspended,
    /// Interaction failed.
    Failed,
}

/// A conversation session tracking interaction history and state.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ConversationSession {
    /// Conversation identity.
    pub identity: ConversationIdentity,
    /// Current state.
    pub state: ConversationState,
    /// Interaction history (input IDs and timestamps).
    pub interaction_history: Vec<(String, i64)>,
    /// Active goals being pursued.
    pub active_goals: Vec<String>,
    /// Context references.
    pub context_references: Vec<String>,
    /// Events emitted during this session.
    pub events: Vec<String>,
    /// Topics tracked for this session (Architecture Chapter 7: topic tracking).
    pub tracked_topics: Vec<String>,
}

impl ConversationSession {
    /// Create a new conversation session.
    pub fn new(identity: ConversationIdentity) -> Self {
        Self {
            identity,
            state: ConversationState::Received,
            interaction_history: Vec::new(),
            active_goals: Vec::new(),
            context_references: Vec::new(),
            events: Vec::new(),
            tracked_topics: Vec::new(),
        }
    }

    /// Advance the conversation state.
    pub fn advance_state(&mut self, new_state: ConversationState) {
        self.state = new_state;
    }

    /// Record an interaction.
    pub fn record_interaction(&mut self, input_id: &str) {
        self.interaction_history
            .push((input_id.to_string(), chrono::Utc::now().timestamp()));
    }

    /// Add an active goal.
    pub fn add_goal(&mut self, goal: &str) {
        if !self.active_goals.contains(&goal.to_string()) {
            self.active_goals.push(goal.to_string());
        }
    }

    /// Add a context reference.
    pub fn add_context_reference(&mut self, reference: &str) {
        self.context_references.push(reference.to_string());
    }

    /// Emit an event.
    pub fn emit_event(&mut self, event: &str) {
        self.events.push(event.to_string());
    }
}

/// Conversation events per Architecture §6.10.
///
/// The variant set mirrors the spec's 18 major events exactly; no extra
/// events are invented beyond the specification.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ConversationEvent {
    /// A conversation session started.
    ConversationStarted,
    /// A conversation session ended.
    ConversationEnded,
    /// A user message was received.
    UserMessage,
    /// An assistant message was generated.
    AssistantMessage,
    /// Memories were retrieved for the conversation.
    MemoryRetrieved,
    /// Experiences were retrieved for the conversation.
    ExperienceRetrieved,
    /// Knowledge was retrieved for the conversation.
    KnowledgeRetrieved,
    /// A goal was updated.
    GoalUpdated,
    /// An intent was detected in user input.
    IntentDetected,
    /// The planner was invoked.
    PlannerInvoked,
    /// A tool was requested.
    ToolRequested,
    /// A tool completed.
    ToolCompleted,
    /// A tool failed.
    ToolFailed,
    /// Reasoning started.
    ReasoningStarted,
    /// Reasoning finished.
    ReasoningFinished,
    /// Learning was triggered.
    LearningTriggered,
    /// A memory was stored.
    MemoryStored,
    /// An experience was stored.
    ExperienceStored,
}

impl ConversationEvent {
    /// Convert event to string label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::ConversationStarted => "ConversationStarted",
            Self::ConversationEnded => "ConversationEnded",
            Self::UserMessage => "UserMessage",
            Self::AssistantMessage => "AssistantMessage",
            Self::MemoryRetrieved => "MemoryRetrieved",
            Self::ExperienceRetrieved => "ExperienceRetrieved",
            Self::KnowledgeRetrieved => "KnowledgeRetrieved",
            Self::GoalUpdated => "GoalUpdated",
            Self::IntentDetected => "IntentDetected",
            Self::PlannerInvoked => "PlannerInvoked",
            Self::ToolRequested => "ToolRequested",
            Self::ToolCompleted => "ToolCompleted",
            Self::ToolFailed => "ToolFailed",
            Self::ReasoningStarted => "ReasoningStarted",
            Self::ReasoningFinished => "ReasoningFinished",
            Self::LearningTriggered => "LearningTriggered",
            Self::MemoryStored => "MemoryStored",
            Self::ExperienceStored => "ExperienceStored",
        }
    }
}

// ============================================================================
// AUTONOMOUS CONVERSATION TYPES
// ============================================================================

/// The structured lifecycle of a conversation interaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AutonomousConversationStage {
    /// User input received.
    InputReceived,
    /// Context assembled from memory, experience, and planner.
    ContextAssembled,
    /// LLM inference executed.
    InferenceExecuted,
    /// Response generated.
    ResponseGenerated,
    /// Experience recorded for learning.
    ExperienceRecorded,
    /// Conversation complete.
    Complete,
}

impl std::fmt::Display for AutonomousConversationStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InputReceived => write!(f, "InputReceived"),
            Self::ContextAssembled => write!(f, "ContextAssembled"),
            Self::InferenceExecuted => write!(f, "InferenceExecuted"),
            Self::ResponseGenerated => write!(f, "ResponseGenerated"),
            Self::ExperienceRecorded => write!(f, "ExperienceRecorded"),
            Self::Complete => write!(f, "Complete"),
        }
    }
}

/// Type of conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AutonomousConversationType {
    /// User-initiated conversation.
    UserInitiated,
    /// Autonomous conversation (no user prompt).
    Autonomous,
    /// System-initiated conversation (e.g., maintenance, update).
    SystemInitiated,
    /// Multi-agent conversation.
    MultiAgent,
}

impl std::fmt::Display for AutonomousConversationType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UserInitiated => write!(f, "UserInitiated"),
            Self::Autonomous => write!(f, "Autonomous"),
            Self::SystemInitiated => write!(f, "SystemInitiated"),
            Self::MultiAgent => write!(f, "MultiAgent"),
        }
    }
}

/// A single conversation turn.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ConversationTurn {
    /// Turn index.
    pub turn_index: u64,
    /// Type of conversation.
    pub conversation_type: AutonomousConversationType,
    /// User input (if any).
    pub user_input: Option<String>,
    /// Context that was assembled.
    pub context_assembled: bool,
    /// LLM model used.
    pub model_used: Option<String>,
    /// Response generated.
    pub response: String,
    /// Whether experience was recorded.
    pub experience_recorded: bool,
    /// Current stage.
    pub stage: AutonomousConversationStage,
}

impl ConversationTurn {
    /// Create a new conversation turn.
    pub fn new(turn_index: u64, conversation_type: AutonomousConversationType) -> Self {
        Self {
            turn_index,
            conversation_type,
            user_input: None,
            context_assembled: false,
            model_used: None,
            response: String::new(),
            experience_recorded: false,
            stage: AutonomousConversationStage::InputReceived,
        }
    }

    /// Progress to the next stage.
    pub fn progress(&mut self, stage: AutonomousConversationStage) {
        self.stage = stage;
    }

    /// Set user input and advance to ContextAssembled.
    pub fn set_input(&mut self, input: String) {
        self.user_input = Some(input);
        self.stage = AutonomousConversationStage::ContextAssembled;
    }

    /// Set response and advance to ResponseGenerated.
    pub fn set_response(&mut self, response: String, model: String) {
        self.response = response;
        self.model_used = Some(model);
        self.stage = AutonomousConversationStage::ResponseGenerated;
    }

    /// Mark experience recorded and complete.
    pub fn record_experience(&mut self) {
        self.experience_recorded = true;
        self.stage = AutonomousConversationStage::Complete;
    }

    /// Check if turn is complete.
    pub fn is_complete(&self) -> bool {
        self.stage == AutonomousConversationStage::Complete
    }
}

/// Conversation context assembled from multiple sources.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AutonomousConversationContext {
    /// Memory data relevant to conversation.
    pub memory_data: String,
    /// Experience data relevant to conversation.
    pub experience_data: String,
    /// Planner data (if applicable).
    pub planner_data: Option<String>,
    /// Current topic tracking.
    pub current_topic: Option<String>,
    /// Confidence in context relevance.
    pub relevance_confidence: f64,
}

impl AutonomousConversationContext {
    /// Create an empty context.
    pub fn empty() -> Self {
        Self {
            memory_data: String::new(),
            experience_data: String::new(),
            planner_data: None,
            current_topic: None,
            relevance_confidence: 0.0,
        }
    }

    /// Check if context has meaningful data.
    pub fn has_data(&self) -> bool {
        !self.memory_data.is_empty() || !self.experience_data.is_empty()
    }
}

/// Context data supplied by the loop runner for autonomous turn generation.
///
/// Per Architecture §6.30, autonomous reflections should synthesize
/// knowledge, experience, and objectives rather than echo placeholder text.
#[derive(Debug, Clone)]
pub struct AutonomousTurnContext {
    /// Current mission statement.
    pub mission: String,
    /// Total goals in the objective queue.
    pub active_objectives_count: usize,
    /// Titles of active objectives (up to 5).
    pub active_objective_titles: Vec<String>,
    /// Total knowledge items stored.
    pub knowledge_item_count: usize,
    /// Title of the most recent experience, if any.
    pub latest_experience_title: Option<String>,
    /// Whether the most recent experience was successful.
    pub latest_experience_outcome: Option<String>,
    /// Lessons from the most recent experience (up to 3).
    pub latest_lessons: Vec<String>,
    /// Number of cycles completed so far.
    pub cycle_count: u32,
    /// Current system phase.
    pub system_phase: String,
    /// The topic being reflected on.
    pub topic: String,
    /// Count of successful strategies recorded.
    pub successful_strategies: usize,
    /// Count of unsuccessful strategies recorded.
    pub unsuccessful_strategies: usize,
}

/// Autonomous conversation state.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AutonomousConversationSession {
    /// Current conversation turns.
    pub turns: Vec<ConversationTurn>,
    /// Current context.
    pub context: AutonomousConversationContext,
    /// Whether autonomous conversation is active.
    pub is_active: bool,
    /// Last user input timestamp.
    pub last_user_input_secs: f64,
    /// Idle timeout before autonomous continuation (seconds).
    pub idle_timeout_secs: f64,
    /// Maximum autonomous turns before requiring user input.
    pub max_autonomous_turns: u64,
    /// Current autonomous turn count.
    pub autonomous_turn_count: u64,
}

impl Default for AutonomousConversationSession {
    fn default() -> Self {
        Self {
            turns: Vec::new(),
            context: AutonomousConversationContext::empty(),
            is_active: false,
            last_user_input_secs: 0.0,
            idle_timeout_secs: 300.0,
            max_autonomous_turns: 10,
            autonomous_turn_count: 0,
        }
    }
}

impl AutonomousConversationSession {
    /// Create a new autonomous conversation state.
    pub fn new(idle_timeout_secs: f64, max_autonomous_turns: u64) -> Self {
        Self {
            idle_timeout_secs,
            max_autonomous_turns,
            ..Self::default()
        }
    }

    /// Check if autonomous conversation should continue.
    pub fn should_continue_autonomous(&self) -> bool {
        self.is_active
            && self.autonomous_turn_count < self.max_autonomous_turns
            && !self.has_active_turn()
    }

    /// Check if there's an active (incomplete) turn.
    pub fn has_active_turn(&self) -> bool {
        self.turns.last().is_some_and(|t| !t.is_complete())
    }

    /// Add a new turn and increment counter if autonomous.
    pub fn add_turn(&mut self, conversation_type: AutonomousConversationType) {
        let turn_index = self.turns.len() as u64;
        if conversation_type == AutonomousConversationType::Autonomous {
            self.autonomous_turn_count += 1;
        }
        self.turns
            .push(ConversationTurn::new(turn_index, conversation_type));
    }

    /// Start autonomous conversation mode.
    pub fn start_autonomous(&mut self) {
        self.is_active = true;
        self.autonomous_turn_count = 0;
    }

    /// Stop autonomous conversation mode.
    pub fn stop_autonomous(&mut self) {
        self.is_active = false;
    }
}

/// State for an active autonomous conversation session.
#[derive(Debug, Clone)]
pub struct ConversationSessionState {
    /// Whether the conversation is active.
    pub is_active: bool,
    /// List of conversation turns.
    pub turns: Vec<ConversationTurn>,
    /// Count of autonomous turns.
    pub autonomous_turn_count: u64,
}

impl ConversationSessionState {
    /// Create a new empty conversation state.
    pub fn new() -> Self {
        Self {
            is_active: false,
            turns: Vec::new(),
            autonomous_turn_count: 0,
        }
    }

    /// Add a new turn to the conversation.
    pub fn add_turn(&mut self, conversation_type: AutonomousConversationType) {
        let index = self.turns.len() as u64;
        let turn = ConversationTurn::new(index, conversation_type);
        self.turns.push(turn);
        if matches!(conversation_type, AutonomousConversationType::Autonomous) {
            self.autonomous_turn_count += 1;
        }
    }
}

impl Default for ConversationSessionState {
    fn default() -> Self {
        Self::new()
    }
}
