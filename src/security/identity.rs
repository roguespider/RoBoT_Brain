//! Security Identity — Per Architecture Chapter 25.5 (Identity System).
//!
//! Every actor inside RoBoT has an identity providing ownership,
//! accountability, permissions, and history.

use std::sync::{LazyLock, RwLock};

use crate::database::repositories;
use crate::security::{read_guard, write_guard};

/// Process-wide identity registry (Architecture §25.5). Populated by
/// [`register_identity`] whenever an MCP caller presents `clientInfo`.
static GLOBAL_IDENTITIES: LazyLock<RwLock<IdentitySystem>> =
    LazyLock::new(|| RwLock::new(IdentitySystem::new()));

/// Identity of the most recently initialized MCP caller. The MCP dispatch
/// gate authorizes every tool call against this actor (§25.6/§25.7).
static CURRENT_ACTOR: LazyLock<RwLock<String>> = LazyLock::new(|| RwLock::new(String::new()));

/// A security identity for an actor in the system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// Unique identity identifier.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Type of actor (e.g., "human", "ai_contributor", "background_worker").
    pub actor_type: String,
}

/// Identities managed by the system.
#[derive(Debug, Clone, Default)]
pub struct IdentitySystem {
    /// All registered identities.
    identities: Vec<Identity>,
}

impl IdentitySystem {
    /// Create a new empty identity system.
    pub fn new() -> Self {
        Self {
            identities: Vec::new(),
        }
    }

    /// Register a new identity.
    pub fn register(&mut self, identity: Identity) {
        self.identities.push(identity);
    }

    /// Get an identity by ID.
    pub fn get(&self, id: &str) -> Option<&Identity> {
        self.identities.iter().find(|i| i.id == id)
    }

    /// List all identity IDs.
    pub fn list_ids(&self) -> Vec<String> {
        self.identities.iter().map(|i| i.id.clone()).collect()
    }

    /// Count total identities.
    pub fn count(&self) -> usize {
        self.identities.len()
    }
}

/// Register an actor identity: deduplicate in the process-wide registry and
/// persist it durably to the `identities` table (Architecture §25.5).
///
/// Live caller: [`crate::security::register_mcp_caller_identity`] (the MCP
/// `initialize` producer).
pub fn register_identity(identity: &Identity) -> Result<(), String> {
    {
        let mut system = write_guard(&GLOBAL_IDENTITIES);
        if system.get(&identity.id).is_none() {
            system.register(identity.clone());
        }
    }
    persist_identity(identity)
}

/// Resolve a registered identity by ID.
///
/// Live caller: [`crate::security::authorize_tool_call`] (the dispatch gate
/// denies actors that are not registered identities).
pub fn resolve_identity(id: &str) -> Option<Identity> {
    let system = read_guard(&GLOBAL_IDENTITIES);
    system.get(id).cloned()
}

/// Set the actor used by the MCP dispatch permission gate.
///
/// Live caller: [`crate::security::register_mcp_caller_identity`].
pub fn set_current_actor(actor: &str) {
    let mut current = write_guard(&CURRENT_ACTOR);
    *current = actor.to_string();
}

/// The actor of the most recently initialized MCP caller; empty before any
/// caller has initialized (unauthenticated).
///
/// Live caller: `ToolHandlerCollection::call_tool` (the dispatch gate) and
/// the MCP memory handler write operations.
pub fn current_actor() -> String {
    read_guard(&CURRENT_ACTOR).clone()
}

/// Persist an identity to the `identities` table (Architecture §25.5:
/// identities are durable).
fn persist_identity(identity: &Identity) -> Result<(), String> {
    match crate::database::sqlite::SqliteDatabase::initialize() {
        Ok(db) => {
            let conn = db
                .connection()
                .map_err(|e| format!("failed to open DB connection: {e}"))?;
            repositories::insert_identity(&conn, &identity.id, &identity.actor_type, &identity.name)
                .map_err(|e| format!("failed to persist identity: {e}"))
        }
        Err(e) => Err(format!("database unavailable: {e}")),
    }
}
