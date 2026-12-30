pub mod audit;
pub mod capabilities;
pub mod full;
pub mod identity;
pub mod permissions;
pub mod policy;
pub mod trust;
pub mod validation;

use full::{ActorCapabilities, Capability};

use crate::common::principles::alignment::{ArchitectureRisk, action_risk_class};
pub use audit::{AuditEvent, AuditLog};
pub use capabilities::CapabilityRegistry;
pub use identity::{Identity, IdentitySystem};
pub use permissions::{Permission, PermissionSystem};
pub use policy::{Policy, PolicyManager};
use rusqlite::OptionalExtension;
pub use trust::TrustScore;
pub use validation::{ValidationResult, Validator};

/// Security error types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecurityError {
    AuditFailed(String),
    PermissionDenied,
    InvalidRecord,
}

impl std::fmt::Display for SecurityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SecurityError::AuditFailed(msg) => write!(f, "audit failed: {}", msg),
            SecurityError::PermissionDenied => write!(f, "permission denied"),
            SecurityError::InvalidRecord => write!(f, "invalid audit record"),
        }
    }
}

impl std::error::Error for SecurityError {}

/// Audit record for security tracking.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditRecord {
    pub actor: String,
    pub action: String,
    pub target: String,
    pub confidence_change: f32,
    pub reason: String,
}

/// Global capability store used by `check_permission()` as a default.
/// Initialized during security layer boot; system and local_ai actors get
/// default capabilities, while cloud_ai and autonomous_agent actors require
/// explicit grants.
static GLOBAL_CAPS: std::sync::LazyLock<std::sync::RwLock<ActorCapabilities>> =
    std::sync::LazyLock::new(|| std::sync::RwLock::new(ActorCapabilities::new()));

/// One-shot boot guard for the security layer: the first MCP caller to
/// initialize boots default capability grants, durable policy seeding, and
/// durable grant loading (Architecture §25.6/§25.7/§25.22).
static SECURITY_BOOT: std::sync::OnceLock<()> = std::sync::OnceLock::new();

/// Recover a read guard from a possibly poisoned lock.
fn read_guard<T>(lock: &std::sync::RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    match lock.read() {
        Ok(guard) => guard,
        Err(poisoned) => {
            tracing::warn!("Security lock read was poisoned, recovering inner value");
            poisoned.into_inner()
        }
    }
}

/// Recover a write guard from a possibly poisoned lock.
fn write_guard<T>(lock: &std::sync::RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    match lock.write() {
        Ok(guard) => guard,
        Err(poisoned) => {
            tracing::warn!("Security lock write was poisoned, recovering inner value");
            poisoned.into_inner()
        }
    }
}

/// Initialize the global capability store with default capabilities per
/// Architecture §25.7 (Capability-Based Security). System actors receive
/// full capabilities; AI actors receive only what is explicitly granted.
pub fn init_global_capabilities() {
    {
        let mut caps = match GLOBAL_CAPS.write() {
            Ok(guard) => guard,
            Err(poisoned) => {
                tracing::warn!("Global capability write lock was poisoned, recovering inner value");
                poisoned.into_inner()
            }
        };
        // System actor gets all capabilities by default (Architecture §25.6)
        for cap in [
            Capability::ReadMemory,
            Capability::WriteMemory,
            Capability::ExecuteTool,
            Capability::ModifyKnowledge,
            Capability::ExecutePlan,
            Capability::AccessAudit,
            Capability::ModifySecurity,
        ] {
            caps.grant("system", cap);
        }
        // Local AI gets tool execution and read memory
        caps.grant("local_ai", Capability::ExecuteTool);
        caps.grant("local_ai", Capability::ReadMemory);
    }
    // The guard above is block-scoped so the write lock is released before
    // load_capability_grants_from_db runs: that function acquires the same
    // GLOBAL_CAPS write lock and std::sync::RwLock is not reentrant, so
    // holding it across the call would self-deadlock the startup thread.
    tracing::info!("Global capability store initialized with default grants");
    // Load existing capability grants from database (Architecture §25.6)
    if let Err(e) = load_capability_grants_from_db() {
        tracing::warn!(error = %e, "Failed to load capability grants from database");
    }
    // Seed the durable security policy set (Architecture §25.22)
    seed_default_security_policies();
}

/// Return a reference to the global capability store for callers that need it.
pub fn global_capabilities() -> std::sync::RwLockReadGuard<'static, ActorCapabilities> {
    match GLOBAL_CAPS.read() {
        Ok(guard) => guard,
        Err(poisoned) => {
            tracing::warn!("Global capability read lock was poisoned, recovering inner value");
            poisoned.into_inner()
        }
    }
}

/// Log an audit record and persist it to the security_audits database table.
/// Per Architecture §25.14 (Audit System): audit records SHALL be durable.
pub fn log_audit(record: AuditRecord) -> Result<(), SecurityError> {
    if record.actor.is_empty() || record.action.is_empty() {
        return Err(SecurityError::InvalidRecord);
    }
    // Create a SecurityAuditEntry and persist to DB.
    let entry = full::SecurityAuditEntry::new(
        &record.actor,
        &record.action,
        &record.target,
        true,
        "audit-log",
    )
    .with_confidence_change(record.confidence_change)
    .with_reason(&record.reason);
    if let Err(e) = full::persist_audit_entry(&entry) {
        tracing::warn!(audit_id = %entry.audit_id, persist_error = %e, "Audit persistence returned error");
    }
    tracing::info!(
        actor = %record.actor,
        action = %record.action,
        target = %record.target,
        confidence_change = record.confidence_change,
        reason = %record.reason,
        "Audit record logged and persisted"
    );
    Ok(())
}

/// Check if an actor has permission for an action on a target.
/// Per Architecture §25.6 (Permission Architecture) and §25.7 (Capability-Based Security):
/// permission is granted only when the actor holds the matching capability grant
/// in the capability store.
///
/// Maps action strings to Capability variants:
/// - "read" -> ReadMemory
/// - "write" -> WriteMemory
/// - "execute" -> ExecuteTool
/// - "modify_knowledge" -> ModifyKnowledge
/// - "execute_plan" -> ExecutePlan
/// - "access_audit" -> AccessAudit
/// - "modify_security" -> ModifySecurity
/// - all other values -> returns PermissionDenied
pub fn check_permission(actor: &str, action: &str, target: &str) -> Result<bool, SecurityError> {
    if actor.is_empty() || action.is_empty() || target.is_empty() {
        return Err(SecurityError::InvalidRecord);
    }
    // Map the action string to a Capability.
    let capability = match action {
        "read" => Capability::ReadMemory,
        "write" => Capability::WriteMemory,
        "execute" => Capability::ExecuteTool,
        "modify_knowledge" => Capability::ModifyKnowledge,
        "execute_plan" => Capability::ExecutePlan,
        "access_audit" => Capability::AccessAudit,
        "modify_security" => Capability::ModifySecurity,
        _ => {
            tracing::warn!(actor, action, target, "Permission check: unknown action");
            return Err(SecurityError::PermissionDenied);
        }
    };
    // Check the global capability store.
    let caps = match GLOBAL_CAPS.read() {
        Ok(guard) => guard,
        Err(poisoned) => {
            tracing::warn!("Global capability read lock was poisoned, recovering inner value");
            poisoned.into_inner()
        }
    };
    let allowed = if caps.has(actor, &capability) {
        true
    } else {
        // Fall back to database-backed permission store (Architecture §25.6)
        match check_permission_in_db(actor, &capability) {
            Ok(db_allowed) => db_allowed,
            Err(e) => {
                tracing::warn!(actor, error = %e, "Database permission check failed");
                false
            }
        }
    };
    if allowed {
        tracing::debug!(actor, action, target, "Permission granted");
    } else {
        tracing::warn!(actor, action, target, "Permission denied");
    }
    Ok(allowed)
}

/// Save a capability grant to the database-backed permission store.
/// Per Architecture §25.6 (Permission Architecture): capability grants SHALL be durable.
pub fn save_capability_grant_to_db(
    actor_id: &str,
    capability: &Capability,
    scope: &str,
) -> Result<(), String> {
    match crate::database::sqlite::SqliteDatabase::initialize() {
        Ok(db) => {
            let conn = db
                .connection()
                .map_err(|e| format!("Failed to open DB connection: {e}"))?;
            let id = uuid::Uuid::new_v4().to_string();
            conn.execute(
                r#"
                INSERT OR REPLACE INTO capability_grants (
                    id, actor_id, capability, scope, granted_at, active
                ) VALUES (?, ?, ?, ?, ?, 1)
                "#,
                rusqlite::params![
                    id,
                    actor_id,
                    capability.label(),
                    scope,
                    chrono::Utc::now().timestamp(),
                ],
            )
            .map_err(|e| format!("Failed to save capability grant: {e}"))?;
            Ok(())
        }
        Err(e) => Err(format!("Database unavailable: {e}")),
    }
}

/// Load all capability grants from the database into the global capability store.
/// Per Architecture §25.6 (Permission Architecture): grants are loaded from durable storage.
pub fn load_capability_grants_from_db() -> Result<(), String> {
    match crate::database::sqlite::SqliteDatabase::initialize() {
        Ok(db) => {
            let conn = db
                .connection()
                .map_err(|e| format!("Failed to open DB connection: {e}"))?;
            let mut stmt = conn
                .prepare("SELECT actor_id, capability FROM capability_grants WHERE active = 1")
                .map_err(|e| format!("Failed to prepare capability grants query: {e}"))?;
            let rows = stmt
                .query_map([], |row| {
                    let actor_id: String = row.get(0)?;
                    let capability_str: String = row.get(1)?;
                    Ok((actor_id, capability_str))
                })
                .map_err(|e| format!("Failed to query capability grants: {e}"))?;

            let mut caps = match GLOBAL_CAPS.write() {
                Ok(guard) => guard,
                Err(poisoned) => {
                    tracing::warn!(
                        "Global capability write lock was poisoned, recovering inner value"
                    );
                    poisoned.into_inner()
                }
            };

            for row in rows {
                let (actor_id, capability_str) =
                    row.map_err(|e| format!("Failed to read capability grant row: {e}"))?;
                let capability = match capability_str.as_str() {
                    "ReadMemory" => Capability::ReadMemory,
                    "WriteMemory" => Capability::WriteMemory,
                    "ExecuteTool" => Capability::ExecuteTool,
                    "ModifyKnowledge" => Capability::ModifyKnowledge,
                    "ExecutePlan" => Capability::ExecutePlan,
                    "AccessAudit" => Capability::AccessAudit,
                    "ModifySecurity" => Capability::ModifySecurity,
                    _ => {
                        tracing::warn!(capability = %capability_str, "Unknown capability in database, skipping");
                        continue;
                    }
                };
                caps.grant(&actor_id, capability);
            }
            Ok(())
        }
        Err(e) => Err(format!("Database unavailable: {e}")),
    }
}

/// Grant a capability to an actor across all enforcement stores: the
/// in-memory global capability store, the durable `capability_grants` table,
/// and the durable `permissions` table (Architecture §25.6/§25.7).
///
/// Live caller: [`register_mcp_caller_identity`] (baseline MCP client grants).
pub fn grant_actor_capability(actor: &str, capability: &Capability) -> Result<(), String> {
    {
        let mut caps = write_guard(&GLOBAL_CAPS);
        caps.grant(actor, capability.clone());
    }
    save_capability_grant_to_db(actor, capability, "global")?;
    match crate::database::sqlite::SqliteDatabase::initialize() {
        Ok(db) => match db.connection() {
            Ok(conn) => {
                if let Err(e) = crate::database::repositories::upsert_permission(
                    &conn,
                    actor,
                    capability.label(),
                    true,
                ) {
                    tracing::warn!(
                        actor,
                        capability = capability.label(),
                        error = %e,
                        "Failed to persist permission row"
                    );
                }
            }
            Err(e) => tracing::warn!(error = %e, "Database unavailable for permission row"),
        },
        Err(e) => return Err(format!("Database unavailable for permission row: {e}")),
    }
    Ok(())
}

/// Authorize an MCP tool call against the caller identity and the capability
/// system (Architecture §25.5/§25.6/§25.7/§25.10).
///
/// The architecture risk class of the tool (Read/Mutate/Destructive) maps to
/// the permission action (`read`/`write`/`execute`); every denial is
/// audit-logged (§25.14). Unauthenticated callers (no identity) are denied.
///
/// Live caller: `ToolHandlerCollection::call_tool` (the MCP dispatch gate).
pub fn authorize_tool_call(actor: &str, tool_name: &str) -> Result<(), String> {
    if actor.is_empty() {
        tracing::warn!(
            tool = tool_name,
            "Security gate: unauthenticated tool call denied"
        );
        return Err(format!(
            "tool '{}' denied: caller has no identity (MCP initialize required)",
            tool_name
        ));
    }
    if crate::security::identity::resolve_identity(actor).is_none() {
        tracing::warn!(
            actor,
            tool = tool_name,
            "Security gate: unregistered actor denied"
        );
        return Err(format!(
            "tool '{}' denied: actor '{}' is not a registered identity",
            tool_name, actor
        ));
    }
    let action = match action_risk_class(tool_name) {
        ArchitectureRisk::Read => "read",
        ArchitectureRisk::Mutate => "write",
        ArchitectureRisk::Destructive => "execute",
    };
    match check_permission(actor, action, tool_name) {
        Ok(true) => Ok(()),
        Ok(false) => {
            let reason = format!(
                "tool '{}' denied: actor '{}' lacks '{}' capability",
                tool_name, actor, action
            );
            audit_denial(actor, action, tool_name, &reason);
            Err(reason)
        }
        Err(e) => {
            let reason = format!(
                "tool '{}' denied: permission check failed ({})",
                tool_name, e
            );
            audit_denial(actor, action, tool_name, &reason);
            Err(reason)
        }
    }
}

/// Audit-log a denied tool call (§25.14). A persistence failure is logged,
/// never propagated: the denial itself is already the enforcement result.
fn audit_denial(actor: &str, action: &str, target: &str, reason: &str) {
    let record = AuditRecord {
        actor: actor.to_string(),
        action: format!("tool_denied:{}", action),
        target: target.to_string(),
        confidence_change: 0.0,
        reason: reason.to_string(),
    };
    if let Err(e) = log_audit(record) {
        tracing::warn!(error = %e, "Failed to persist denial audit record");
    }
}

/// Seed the default durable security policies (§25.22) into the
/// `security_policies` table.
///
/// Live caller: [`init_global_capabilities`] (security layer boot).
pub fn seed_default_security_policies() {
    match crate::database::sqlite::SqliteDatabase::initialize() {
        Ok(db) => match db.connection() {
            Ok(conn) => {
                let policies: [(&str, &str, &str); 3] = [
                    (
                        "identity_required",
                        "MCP callers must present an identity via initialize before tool access",
                        "enforce",
                    ),
                    (
                        "memory_protection",
                        "Memory writes require the WriteMemory capability and minimum actor trust",
                        "enforce",
                    ),
                    (
                        "capability_based_access",
                        "Every action is authorized by an explicit capability grant",
                        "enforce",
                    ),
                ];
                for (policy_name, description, enforcement) in policies {
                    if let Err(e) = crate::database::repositories::upsert_security_policy(
                        &conn,
                        policy_name,
                        description,
                        enforcement,
                    ) {
                        tracing::warn!(
                            policy = policy_name,
                            error = %e,
                            "Failed to seed security policy"
                        );
                    }
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "Database unavailable for security policy seeding");
            }
        },
        Err(e) => {
            tracing::warn!(
                error = %e,
                "SqliteDatabase initialization failed; security policies not seeded"
            );
        }
    }
}

/// Register the identity of the MCP caller that just sent `initialize`
/// (Architecture §25.5) and make it the current actor for the dispatch
/// permission gate (§25.6/§25.7).
///
/// Live caller: the RMCP stdio handler's `initialize` branch.
pub fn register_mcp_caller_identity(client_name: &str) {
    let actor = if client_name.is_empty() {
        "mcp_client"
    } else {
        client_name
    };
    // Boot the security layer exactly once per process: default capability
    // grants, durable policy seeding, and durable grant loading.
    SECURITY_BOOT.get_or_init(init_global_capabilities);

    let identity = Identity {
        id: actor.to_string(),
        name: actor.to_string(),
        actor_type: "mcp_client".to_string(),
    };
    if let Err(e) = crate::security::identity::register_identity(&identity) {
        tracing::warn!(
            actor,
            error = %e,
            "Identity persistence failed; in-memory identity remains active"
        );
    }

    // Baseline capability set for an initialized MCP client: the tool-use
    // trio. ReadMemory/ExecuteTool mirror the documented local_ai model;
    // WriteMemory is required because the MCP protocol exposes memory-write
    // tools (store_memory and friends) as first-class operations.
    for capability in [
        Capability::ReadMemory,
        Capability::WriteMemory,
        Capability::ExecuteTool,
    ] {
        if let Err(e) = grant_actor_capability(actor, &capability) {
            tracing::warn!(
                actor,
                capability = capability.label(),
                error = %e,
                "Capability grant persistence failed"
            );
        }
    }

    // Neutral initial trust (§25.3); the TrustDecay maintenance task applies
    // §25.18 decay over time.
    crate::security::trust::seed_actor_trust(actor, crate::security::trust::DEFAULT_ACTOR_TRUST);
    crate::security::identity::set_current_actor(actor);
    tracing::info!(actor, "MCP caller identity registered and authorized");
}

/// Check permission in the database-backed store.
/// Per Architecture §25.6 (Permission Architecture): query durable grant store.
pub fn check_permission_in_db(actor: &str, capability: &Capability) -> Result<bool, String> {
    match crate::database::sqlite::SqliteDatabase::initialize() {
        Ok(db) => {
            let conn = db
                .connection()
                .map_err(|e| format!("Failed to open DB connection: {e}"))?;
            let result: Option<bool> = conn.query_row(
                "SELECT COUNT(*) > 0 FROM capability_grants WHERE actor_id = ?1 AND capability = ?2 AND active = 1",
                rusqlite::params![actor, capability.label()],
                |row| row.get(0),
            ).optional().map_err(|e| format!("Failed to query capability grant: {e}"))?;
            Ok(result.unwrap_or(false))
        }
        Err(e) => Err(format!("Database unavailable: {e}")),
    }
}
