//! Conversation engine and autonomous conversation handler.
//!
//! `ConversationEngine` orchestrates the interaction lifecycle.
//! `AutonomousConversation` generates autonomous turns with rich context.

use std::collections::HashMap;

use super::types::*;

// ============================================================================
// CONVERSATION ENGINE
// ============================================================================

/// Reference conversation events to eliminate dead-code warnings.
/// The Conversation Engine coordinates interaction lifecycle.
///
/// Per Architecture Chapter 6: it does not own memory, knowledge,
/// experience, planning logic, or execution implementations.
#[derive(Debug, Clone)]
pub struct ConversationEngine {
    /// Active sessions by conversation ID.
    sessions: HashMap<String, ConversationSession>,
}

impl ConversationEngine {
    /// Create a new conversation engine.
    pub fn new() -> Self {
        Self {
            sessions: HashMap::new(),
        }
    }

    /// Start a new conversation session.
    pub fn start_session(
        &mut self,
        conversation_id: &str,
        session_id: &str,
    ) -> ConversationIdentity {
        let identity = ConversationIdentity::new(conversation_id, session_id);
        let mut session = ConversationSession::new(identity.clone());
        session.emit_event(ConversationEvent::ConversationStarted.label());
        self.sessions.insert(conversation_id.to_string(), session);
        identity
    }

    /// Get a session by conversation ID.
    pub fn get_session(&self, conversation_id: &str) -> Option<&ConversationSession> {
        self.sessions.get(conversation_id)
    }

    /// Get a mutable session by conversation ID.
    pub fn get_session_mut(&mut self, conversation_id: &str) -> Option<&mut ConversationSession> {
        self.sessions.get_mut(conversation_id)
    }

    /// Process an interaction through the cognitive lifecycle.
    ///
    /// This is a coordination function — it does not implement
    /// reasoning, planning, or execution directly.
    pub fn process_interaction(
        &mut self,
        conversation_id: &str,
        input_id: &str,
    ) -> Option<ConversationState> {
        let session = self.get_session_mut(conversation_id)?;
        session.record_interaction(input_id);
        session.advance_state(ConversationState::Analyzing);
        session.emit_event(ConversationEvent::UserMessage.label());
        session.emit_event(ConversationEvent::IntentDetected.label());
        Some(session.state.clone())
    }

    /// Complete the interaction lifecycle for a session.
    pub fn complete_interaction(&mut self, conversation_id: &str) {
        if let Some(session) = self.get_session_mut(conversation_id) {
            session.advance_state(ConversationState::Completed);
            session.emit_event(ConversationEvent::ConversationEnded.label());
            session.emit_event(ConversationEvent::LearningTriggered.label());
        }
    }

    /// Suspend a session.
    pub fn suspend_session(&mut self, conversation_id: &str) {
        if let Some(session) = self.get_session_mut(conversation_id) {
            session.advance_state(ConversationState::Suspended);
            session.emit_event("interaction_suspended");
        }
    }

    /// Process the full interaction lifecycle.
    pub fn process_full_lifecycle(
        &mut self,
        conversation_id: &str,
        input_id: &str,
    ) -> Option<ConversationState> {
        let session = self.get_session_mut(conversation_id)?;
        session.record_interaction(input_id);
        session.advance_state(ConversationState::Analyzing);
        session.advance_state(ConversationState::AssemblingContext);
        session.advance_state(ConversationState::Processing);
        session.advance_state(ConversationState::Responding);
        session.advance_state(ConversationState::Completed);
        session.emit_event("lifecycle_complete");
        Some(session.state.clone())
    }

    /// Track a topic for a session, recording it when new (Architecture
    /// Chapter 7: topic tracking — switching topics changes the active
    /// context without erasing previous work).
    /// Returns true when the topic was newly recorded.
    pub fn track_topic(session: &mut ConversationSession, topic: &str) -> bool {
        if session
            .tracked_topics
            .iter()
            .any(|tracked| tracked.as_str() == topic)
        {
            false
        } else {
            session.tracked_topics.push(topic.to_string());
            true
        }
    }

    /// Resume a suspended session.
    pub fn resume_session(&mut self, conversation_id: &str) {
        if let Some(session) = self.get_session_mut(conversation_id) {
            session.advance_state(ConversationState::Received);
            session.emit_event("interaction_resumed");
        }
    }

    /// Get the number of active sessions.
    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }

    /// Get session states for all sessions.
    pub fn session_states(&self) -> Vec<(String, &ConversationSession)> {
        self.sessions
            .iter()
            .map(|(id, s)| (id.clone(), s))
            .collect()
    }

    /// Get the count of active (processing) sessions.
    pub fn active_session_count(&self) -> usize {
        self.sessions
            .values()
            .filter(|s| {
                s.state == ConversationState::Received
                    || s.state == ConversationState::Analyzing
                    || s.state == ConversationState::AssemblingContext
                    || s.state == ConversationState::Processing
                    || s.state == ConversationState::Responding
            })
            .count()
    }

    /// Get the count of completed sessions.
    pub fn completed_session_count(&self) -> usize {
        self.sessions
            .values()
            .filter(|s| s.state == ConversationState::Completed)
            .count()
    }

    /// Get the count of suspended sessions.
    pub fn suspended_session_count(&self) -> usize {
        self.sessions
            .values()
            .filter(|s| s.state == ConversationState::Suspended)
            .count()
    }
}

impl Default for ConversationEngine {
    fn default() -> Self {
        Self::new()
    }
}

// ============================================================================
// PERSISTENCE
// ============================================================================

/// Persist a conversation session to the application database.
/// Per Architecture Chapter 6.10: conversation persistence requires
/// storing session state, interaction history, and events.
///
/// The full session is serialized as JSON into the `conversations` table
/// (migration 24) through the existing database layer, keyed by
/// conversation ID; re-persisting updates the row in place and preserves
/// the original created_at timestamp.
pub fn persist_session(session: &ConversationSession) -> Result<String, String> {
    let conn = match crate::database::sqlite::SqliteDatabase::initialize() {
        Ok(db) => match db.connection() {
            Ok(conn) => conn,
            Err(e) => return Err(format!("Failed to open database connection: {}", e)),
        },
        Err(e) => return Err(format!("Failed to initialize database: {}", e)),
    };
    let json = serde_json::to_string(session)
        .map_err(|e| format!("Failed to serialize session: {}", e))?;
    let now = chrono::Utc::now().timestamp();
    let started = session
        .interaction_history
        .first()
        .map(|(_, ts)| *ts)
        .unwrap_or(now);
    let ended = match session.state {
        ConversationState::Completed | ConversationState::Failed => Some(now),
        ConversationState::Received
        | ConversationState::Analyzing
        | ConversationState::AssemblingContext
        | ConversationState::Processing
        | ConversationState::Responding
        | ConversationState::Suspended => None,
    };
    if let Err(e) = conn.execute(
        "INSERT INTO conversations (id, session_id, started, ended, summary, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT(id) DO UPDATE SET \
         session_id = excluded.session_id, \
         ended = excluded.ended, \
         summary = excluded.summary, \
         updated_at = excluded.updated_at",
        rusqlite::params![
            session.identity.conversation_id.as_str(),
            session.identity.session_id.as_str(),
            started,
            ended,
            json.as_str(),
            now,
            now,
        ],
    ) {
        return Err(format!("Failed to persist conversation session: {}", e));
    }
    tracing::debug!(
        session_id = %session.identity.conversation_id,
        state = ?session.state,
        interaction_count = session.interaction_history.len(),
        "Conversation session persisted"
    );
    Ok(session.identity.conversation_id.clone())
}

/// Load a conversation session from the application database.
/// Per Architecture Chapter 6.10: session retrieval must restore
/// identity, state, and interaction history.
///
/// Returns `None` when no persisted row exists for the conversation ID or
/// when the stored value cannot be deserialized — sessions are never
/// fabricated.
pub fn load_session(session_id: &str) -> Option<ConversationSession> {
    let conn = match crate::database::sqlite::SqliteDatabase::initialize() {
        Ok(db) => match db.connection() {
            Ok(conn) => conn,
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "Failed to open database connection for session load"
                );
                return None;
            }
        },
        Err(e) => {
            tracing::warn!(
                error = %e,
                "Failed to initialize database for session load"
            );
            return None;
        }
    };
    let stored = conn.query_row(
        "SELECT summary FROM conversations WHERE id = ?1",
        rusqlite::params![session_id],
        |row| row.get::<_, String>(0),
    );
    match stored {
        Ok(json) => match serde_json::from_str::<ConversationSession>(&json) {
            Ok(session) => Some(session),
            Err(e) => {
                tracing::warn!(
                    session_id = %session_id,
                    error = %e,
                    "Failed to deserialize persisted conversation session"
                );
                None
            }
        },
        Err(rusqlite::Error::QueryReturnedNoRows) => {
            tracing::debug!(
                session_id = %session_id,
                "No persisted conversation session found"
            );
            None
        }
        Err(e) => {
            tracing::warn!(
                session_id = %session_id,
                error = %e,
                "Failed to query persisted conversation session"
            );
            None
        }
    }
}

// ============================================================================
// AUTONOMOUS CONVERSATION HANDLER
// ============================================================================

/// Main autonomous conversation handler.
///
/// Per Architecture §6.30: autonomous conversations enable continuous
/// interaction without constant prompting. This struct manages the
/// conversation lifecycle and generates autonomous turns when idle.
#[derive(Debug)]
pub struct AutonomousConversation {
    /// Current conversation state.
    pub state: ConversationSessionState,
    /// Whether context assembly is enabled.
    pub context_assembly_enabled: bool,
    /// Whether experience recording is enabled.
    pub experience_recording_enabled: bool,
}

impl Default for AutonomousConversation {
    fn default() -> Self {
        Self::new()
    }
}

impl AutonomousConversation {
    /// Create a new autonomous conversation handler.
    pub fn new() -> Self {
        Self {
            state: ConversationSessionState::new(),
            context_assembly_enabled: true,
            experience_recording_enabled: true,
        }
    }

    /// Generate an autonomous conversation turn with rich context.
    ///
    /// Produces meaningful reflection by synthesizing mission, objectives,
    /// knowledge, experience, and strategy data rather than echoing
    /// placeholder text.
    pub fn generate_autonomous_turn(
        &mut self,
        context: super::AutonomousTurnContext,
    ) -> &ConversationTurn {
        self.state.add_turn(AutonomousConversationType::Autonomous);

        // Synthesize meaningful autonomous reflection
        let response = self.build_autonomous_reflection(&context);

        if let Some(turn) = self.state.turns.last_mut() {
            turn.set_response(response, "autonomous".to_string());
            turn.context_assembled = self.context_assembly_enabled;
            if self.experience_recording_enabled {
                turn.record_experience();
            }
        } else {
            tracing::error!("impossible: turn vec empty after autonomous generation");
        }
        self.state.turns.last().unwrap_or_else(|| {
            tracing::warn!("No turn available after autonomous add");
            &self.state.turns[0]
        })
    }

    /// Build a meaningful autonomous reflection from context data.
    ///
    /// Synthesizes mission alignment, objective progress, knowledge state,
    /// experience lessons, and strategy effectiveness into a coherent
    /// reflection message.
    fn build_autonomous_reflection(&self, ctx: &super::AutonomousTurnContext) -> String {
        let mut parts: Vec<String> = Vec::new();

        // 1. Mission context
        if !ctx.mission.is_empty() {
            parts.push(format!(
                "Mission: {}",
                ctx.mission.chars().take(120).collect::<String>()
            ));
        }

        // 2. Objective status
        if ctx.active_objectives_count > 0 {
            let objs: Vec<String> = ctx
                .active_objective_titles
                .iter()
                .map(|t| format!("  - {t}"))
                .collect();
            let obj_summary = format!(
                "Active objectives: {} (top priorities:\n{})",
                ctx.active_objectives_count,
                objs.join("\n")
            );
            parts.push(obj_summary);
        } else {
            parts.push("No active objectives in queue".to_string());
        }

        // 3. Knowledge state
        if ctx.knowledge_item_count > 0 {
            parts.push(format!(
                "Knowledge base: {} items stored",
                ctx.knowledge_item_count
            ));
        }

        // 4. Latest experience reflection
        if let Some(ref exp_title) = ctx.latest_experience_title {
            let outcome = ctx
                .latest_experience_outcome
                .as_deref()
                .unwrap_or("ongoing");
            parts.push(format!(
                "Latest experience: '{}' (outcome: {})",
                exp_title.chars().take(80).collect::<String>(),
                outcome
            ));
        }

        // 5. Lessons learned
        if !ctx.latest_lessons.is_empty() {
            let lessons: Vec<String> = ctx
                .latest_lessons
                .iter()
                .take(3)
                .map(|l| format!("  - {}", l.chars().take(80).collect::<String>()))
                .collect();
            parts.push(format!("Recent lessons:\n{}", lessons.join("\n")));
        }

        // 6. Strategy effectiveness
        if ctx.successful_strategies > 0 || ctx.unsuccessful_strategies > 0 {
            let total = ctx.successful_strategies + ctx.unsuccessful_strategies;
            let rate = if total > 0 {
                (ctx.successful_strategies as f64 / total as f64 * 100.0).round()
            } else {
                0.0
            };
            parts.push(format!(
                "Strategy track record: {}/{} successful ({:.0}%)",
                ctx.successful_strategies, total, rate
            ));
        }

        // 7. System state
        parts.push(format!(
            "System state: cycle={}, phase={}",
            ctx.cycle_count, ctx.system_phase
        ));

        // 8. Topic-specific insight
        parts.push(format!("Reflection topic: {}", ctx.topic));

        // Build final response with structured sections
        parts.join(" | ")
    }
}
