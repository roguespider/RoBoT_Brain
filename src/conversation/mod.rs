//! Conversation Engine — Interaction orchestration (Architecture Chapter 6).
//!
//! The Conversation Engine coordinates external interaction through a
//! controlled cognitive lifecycle without owning long-term memory,
//! knowledge, experience, or execution logic.
//!
//! The `communication` submodule holds the internal event protocol
//! (EventBus/InternalEvent) per Architecture Chapter 15; the live ACP and
//! MCP transport paths live in `crate::api::bridge::app::acp` and
//! `crate::api::mcp`.

pub mod communication;
mod engine;
pub mod types;

// Re-export public types for backward compatibility and external access
pub use engine::{AutonomousConversation, ConversationEngine, load_session, persist_session};
pub use types::{
    AutonomousConversationContext, AutonomousConversationSession, AutonomousConversationStage,
    AutonomousConversationType, AutonomousTurnContext, ConversationEvent, ConversationIdentity,
    ConversationSession, ConversationSessionState, ConversationState, ConversationTurn,
};
