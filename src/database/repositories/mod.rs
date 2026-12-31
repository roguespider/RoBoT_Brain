//! Database repositories — per Architecture §21 (Storage Architecture) and
//! the Appendix A directory layout (`database/repositories/`).
//!
//! This module hosts the DB-layer INSERT/Upsert functions for the spec tables
//! owned by the workers, retrieval, event router, control plane, confidence,
//! storage audit, and configuration subsystems. Every function here has a
//! live production caller (named in its doc comment); none is a placeholder.
//!
//! Two item-3 tables already have live INSERT functions elsewhere and are
//! intentionally NOT duplicated here:
//! - `memory_nodes`: [`crate::memory::graph::insert_node`] inserts into it
//!   (live caller: [`crate::knowledge::extraction::apply_extractions`]); the
//!   table itself is created by migration 34 (`schema_convergence`).
//! - `capability_grants`: [`crate::security`] writes and reads it
//!   (`grant_capability` / `load_capability_grants_from_db`).
//!
//! The former generic `Repository<T>` trait skeleton is superseded by these
//! concrete per-table functions, consolidating onto the single live pattern
//! used by `crate::database::queries` (one concrete function set per table).

use anyhow::Result;
use chrono::Utc;
use rusqlite::Connection;
use rusqlite::params;
use uuid::Uuid;

/// Insert a queued background worker task (`worker_tasks`, spec §23.8).
///
/// Live caller: `BackgroundWorkerSystem::process_tasks` in
/// `src/workers/mod.rs` (scheduled worker cycle).
pub fn insert_worker_task(
    conn: &Connection,
    task_type: &str,
    priority: &str,
    payload: Option<&str>,
) -> Result<String> {
    let id = Uuid::new_v4().to_string();
    let created_at = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO worker_tasks (id, task_type, priority, status, payload, created_at) \
         VALUES (?1, ?2, ?3, 'pending', ?4, ?5)",
        params![&id, task_type, priority, payload, created_at],
    )?;
    Ok(id)
}

/// Record the live state of a background worker (`worker_status`, spec §23.8).
///
/// Live caller: `BackgroundWorkerSystem::process_tasks` in
/// `src/workers/mod.rs` (scheduled worker cycle).
pub fn upsert_worker_status(
    conn: &Connection,
    worker_name: &str,
    state: &str,
    current_task: Option<&str>,
) -> Result<()> {
    let last_heartbeat = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT OR REPLACE INTO worker_status (worker_name, state, last_heartbeat, current_task) \
         VALUES (?1, ?2, ?3, ?4)",
        params![worker_name, state, last_heartbeat, current_task],
    )?;
    Ok(())
}

/// Record a completed worker task (`worker_history`, spec §23.8).
///
/// Live caller: `BackgroundWorkerSystem::process_tasks` in
/// `src/workers/mod.rs` (scheduled worker cycle).
pub fn insert_worker_history(
    conn: &Connection,
    task_id: &str,
    worker: &str,
    result: &str,
    duration_ms: Option<i64>,
) -> Result<()> {
    let timestamp = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO worker_history (task_id, worker, result, duration_ms, timestamp) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![task_id, worker, result, duration_ms, timestamp],
    )?;
    Ok(())
}

/// Record a worker failure (`worker_errors`, spec §23.8).
///
/// Live caller: `BackgroundWorkerSystem::process_tasks` in
/// `src/workers/mod.rs` (scheduled worker cycle).
pub fn insert_worker_error(
    conn: &Connection,
    worker_name: &str,
    task_id: Option<&str>,
    error: &str,
) -> Result<()> {
    let timestamp = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO worker_errors (worker_name, task_id, error, timestamp) \
         VALUES (?1, ?2, ?3, ?4)",
        params![worker_name, task_id, error, timestamp],
    )?;
    Ok(())
}

/// Record a retrieval pipeline query (`retrieval_queries`, spec Chapter 16).
///
/// Live caller: `execute_search_memory` in
/// `src/api/bridge/tools/memory/handlers/search.rs` (the `search_memory`
/// MCP tool).
pub fn insert_retrieval_query(
    conn: &Connection,
    original_query: &str,
    expanded_terms: &str,
    sources: &str,
    limit_count: i64,
    confidence_threshold: f64,
) -> Result<String> {
    let query_id = Uuid::new_v4().to_string();
    let created_at = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO retrieval_queries \
         (query_id, original_query, expanded_terms, sources, limit_count, confidence_threshold, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            &query_id,
            original_query,
            expanded_terms,
            sources,
            limit_count,
            confidence_threshold,
            created_at
        ],
    )?;
    Ok(query_id)
}

/// The row fields of a routed event (`routed_events`, spec Chapter 4 event
/// router), grouped into one params struct so the insert keeps a stable,
/// readable signature.
pub struct RoutedEventParams<'a> {
    /// Origin subsystem of the message.
    pub source_subsystem: &'a str,
    /// Destination subsystem of the message.
    pub target_subsystem: &'a str,
    /// Serialized message payload.
    pub payload: &'a str,
    /// Conversation id when the message participates in a conversation.
    pub correlation_id: Option<&'a str>,
    /// Stable wire label of the message type.
    pub direction: &'a str,
    /// Schema version of the payload, when known.
    pub schema_version: Option<&'a str>,
    /// Reply-to reference, when present.
    pub provenance: Option<&'a str>,
}

/// Record a routed event (`routed_events`, spec Chapter 4 event router).
///
/// Live caller: `AcpRouter::record_routed_event` in
/// `src/api/acp/router.rs` (every message entering the live ACP router).
pub fn insert_routed_event(conn: &Connection, event: RoutedEventParams<'_>) -> Result<String> {
    let event_id = Uuid::new_v4().to_string();
    let timestamp = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO routed_events \
         (event_id, source_subsystem, target_subsystem, payload, correlation_id, direction, timestamp, schema_version, provenance) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            &event_id,
            event.source_subsystem,
            event.target_subsystem,
            event.payload,
            event.correlation_id,
            event.direction,
            timestamp,
            event.schema_version,
            event.provenance
        ],
    )?;
    Ok(event_id)
}

/// Record a developer interface command (`developer_commands`, spec Chapter 28).
///
/// Live caller: `DeveloperInterfaceToolsHandler::execute_control_command`
/// in `src/api/mcp/handlers/developer_interface_handler.rs` (the
/// `developer_execute_command` MCP tool).
pub fn insert_developer_command(
    conn: &Connection,
    command_name: &str,
    parameters: Option<&str>,
    result: Option<&str>,
) -> Result<String> {
    let command_id = Uuid::new_v4().to_string();
    let timestamp = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO developer_commands (command_id, command_name, parameters, timestamp, result) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![&command_id, command_name, parameters, timestamp, result],
    )?;
    Ok(command_id)
}

/// Record a confidence-system score (`confidence_scores`, spec Chapter 19).
///
/// Live caller: `MemoryEngine::store` in `src/memory/mod.rs` (every memory
/// store records its Fact-domain confidence assessment).
pub fn insert_confidence_score(
    conn: &Connection,
    domain: &str,
    value: f64,
    source: &str,
    evidence: Option<&str>,
    correlation_id: Option<&str>,
) -> Result<String> {
    let score_id = Uuid::new_v4().to_string();
    let timestamp = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO confidence_scores (score_id, domain, value, source, timestamp, evidence, correlation_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![&score_id, domain, value, source, timestamp, evidence, correlation_id],
    )?;
    Ok(score_id)
}

/// The row fields of a storage audit entry (`storage_audits`, spec Chapter
/// 21), grouped into one params struct so the insert keeps a stable,
/// readable signature.
pub struct StorageAuditParams<'a> {
    /// Identifier of the stored datum.
    pub data_id: &'a str,
    /// Storage layer the datum landed in.
    pub layer: &'a str,
    /// Operation that produced the audit entry.
    pub action: &'a str,
    /// Actor responsible for the operation.
    pub actor: &'a str,
    /// Schema version of the datum, when known.
    pub schema_version: Option<&'a str>,
    /// Version of the datum itself, when known.
    pub data_version: Option<&'a str>,
    /// Provenance references joined for the audit trail.
    pub provenance: Option<&'a str>,
}

/// Record a storage audit entry (`storage_audits`, spec Chapter 21).
///
/// Live caller: `execute_store_memory` in
/// `src/api/bridge/tools/memory/handlers/store.rs` (the `store_memory`
/// MCP tool).
pub fn insert_storage_audit(conn: &Connection, audit: StorageAuditParams<'_>) -> Result<String> {
    let audit_id = Uuid::new_v4().to_string();
    let timestamp = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO storage_audits \
         (audit_id, data_id, layer, action, actor, timestamp, schema_version, data_version, provenance) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            &audit_id,
            audit.data_id,
            audit.layer,
            audit.action,
            audit.actor,
            timestamp,
            audit.schema_version,
            audit.data_version,
            audit.provenance
        ],
    )?;
    Ok(audit_id)
}

/// Insert or update a configuration value (`configuration`, spec Appendix B
/// Core tables).
///
/// Live caller: the `BootstrapStep::ConfigInit` arm of `run_bootstrap` in
/// `src/deployment/bootstrap.rs` (startup persistence of the feature flags and
/// the active runtime profile).
pub fn upsert_configuration(
    conn: &Connection,
    key: &str,
    value: &str,
    category: Option<&str>,
    description: Option<&str>,
) -> Result<()> {
    let now = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO configuration (key, value, category, description, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![
            key,
            value,
            category.unwrap_or("user_preferences"),
            description.unwrap_or(""),
            now,
            now
        ],
    )?;
    Ok(())
}

/// The row fields of a context lifecycle transition (`context_lifecycle`,
/// spec Chapter 15), grouped into one params struct so the insert keeps a
/// stable, readable signature.
pub struct ContextLifecycleParams<'a> {
    /// Correlation id of the context being tracked.
    pub correlation_id: &'a str,
    /// Lifecycle stage label.
    pub stage: &'a str,
    /// Whether the context is active.
    pub active: bool,
    /// Whether the context completed.
    pub completed: bool,
    /// Whether the context was disposed.
    pub disposed: bool,
    /// Start timestamp (unix seconds).
    pub started_at: i64,
    /// Completion timestamp (unix seconds), when completed.
    pub completed_at: Option<i64>,
}

/// Record a context lifecycle transition (`context_lifecycle`, spec Chapter 15).
///
/// Live caller: `ContextEngine` in `src/context/mod.rs`
/// (`assemble_context` advances the lifecycle per assembly,
/// `dispose_context`/`expire_context` mark it disposed).
pub fn insert_context_lifecycle(
    conn: &Connection,
    lifecycle: ContextLifecycleParams<'_>,
) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO context_lifecycle \
         (correlation_id, stage, active, completed, disposed, started_at, completed_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            lifecycle.correlation_id,
            lifecycle.stage,
            lifecycle.active,
            lifecycle.completed,
            lifecycle.disposed,
            lifecycle.started_at,
            lifecycle.completed_at
        ],
    )?;
    Ok(())
}

/// Insert or update an actor identity (`identities`, spec §25.22 / Appendix B).
///
/// Live caller: `security::identity::register_identity` (the MCP initialize
/// identity producer).
pub fn insert_identity(
    conn: &Connection,
    id: &str,
    actor_type: &str,
    display_name: &str,
) -> Result<()> {
    let now = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO identities (id, actor_type, display_name, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?4) \
         ON CONFLICT(id) DO UPDATE SET actor_type = excluded.actor_type, \
         display_name = excluded.display_name, updated_at = excluded.updated_at",
        params![id, actor_type, display_name, now],
    )?;
    Ok(())
}

/// Insert or update an actor permission (`permissions`, spec §25.22).
///
/// Live caller: `security::grant_actor_capability` (capability grants are
/// durable in both `capability_grants` and `permissions`).
pub fn upsert_permission(
    conn: &Connection,
    identity_id: &str,
    permission: &str,
    allowed: bool,
) -> Result<()> {
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO permissions (id, identity_id, permission, allowed, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT(identity_id, permission) DO UPDATE SET allowed = excluded.allowed",
        params![id, identity_id, permission, allowed, now],
    )?;
    Ok(())
}

/// Insert or update an actor trust score (`trust_scores`, spec §25.22).
///
/// Live caller: the maintenance worker's `TrustDecay` task (decayed scores
/// are persisted so trust decay survives restarts).
pub fn upsert_trust_score(
    conn: &Connection,
    subject_id: &str,
    trust_dimension: &str,
    score: f32,
) -> Result<()> {
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO trust_scores (id, subject_id, trust_dimension, score, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT(subject_id, trust_dimension) DO UPDATE SET score = excluded.score, \
         updated_at = excluded.updated_at",
        params![id, subject_id, trust_dimension, score as f64, now],
    )?;
    Ok(())
}

/// Insert or update a security policy (`security_policies`, spec §25.22).
///
/// Live caller: `security::seed_default_security_policies` (boot seeding).
pub fn upsert_security_policy(
    conn: &Connection,
    policy_name: &str,
    description: &str,
    enforcement: &str,
) -> Result<()> {
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO security_policies (id, policy_name, description, enforcement, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?5) \
         ON CONFLICT(policy_name) DO UPDATE SET description = excluded.description, \
         enforcement = excluded.enforcement, updated_at = excluded.updated_at",
        params![id, policy_name, description, enforcement, now],
    )?;
    Ok(())
}

/// Insert an evolution candidate row (`evolution_candidates`, spec §26.21).
///
/// Live caller: the evolution engine's `create_behavior`.
pub fn insert_evolution_candidate(
    conn: &Connection,
    title: &str,
    current_state: &str,
    proposed_change: &str,
    status: &str,
    evidence: &str,
) -> Result<()> {
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO evolution_candidates (id, title, current_state, proposed_change, status, evidence, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![id, title, current_state, proposed_change, status, evidence, now],
    )?;
    Ok(())
}

/// Insert an evolution evaluation row (`evolution_evaluations`, spec §26.21).
///
/// Live caller: the evolution engine's `record_result` (one evaluation per
/// recorded behavior application).
pub fn insert_evolution_evaluation(
    conn: &Connection,
    candidate_id: &str,
    evaluation: &str,
    result: &str,
    confidence: f32,
) -> Result<()> {
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO evolution_evaluations (id, candidate_id, evaluation, result, confidence, evaluated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, candidate_id, evaluation, result, confidence as f64, now],
    )?;
    Ok(())
}

/// Insert an evolution history row (`evolution_history`, spec §26.21).
///
/// Live caller: the evolution engine's `record_result` (one row per behavior
/// status transition).
pub fn insert_evolution_history(
    conn: &Connection,
    candidate_id: &str,
    change_summary: &str,
    outcome: &str,
) -> Result<()> {
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO evolution_history (id, candidate_id, change_summary, outcome, recorded_at) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, candidate_id, change_summary, outcome, now],
    )?;
    Ok(())
}

/// Insert an evolution promotion row (`evolution_promotions`, spec §26.21).
///
/// Live caller: the evolution engine's `record_result` (promotion transitions
/// only).
pub fn insert_evolution_promotion(
    conn: &Connection,
    candidate_id: &str,
    promotion_type: &str,
    approved: bool,
) -> Result<()> {
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO evolution_promotions (id, candidate_id, promotion_type, approved, promoted_at) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, candidate_id, promotion_type, approved, now],
    )?;
    Ok(())
}

/// Insert a worker event row (`worker_events`, spec §27.10 trace storage).
///
/// Live caller: the maintenance worker's `run_all_scheduled` (one event per
/// task outcome).
pub fn insert_worker_event(
    conn: &Connection,
    worker_name: &str,
    event_type: &str,
    correlation_id: &str,
    payload: &str,
) -> Result<()> {
    let id = Uuid::new_v4().to_string();
    let timestamp = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO worker_events (id, worker_name, event_type, correlation_id, payload, timestamp) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, worker_name, event_type, correlation_id, payload, timestamp],
    )?;
    Ok(())
}

/// Insert an execution trace row (`execution_traces`, spec §27.10 trace
/// storage).
///
/// Live caller: the workflow engine's `execute_workflow_with_recovery`.
pub fn insert_execution_trace(
    conn: &Connection,
    execution_id: &str,
    trace_id: &str,
    subsystem: &str,
    event_count: i64,
    duration: i64,
) -> Result<()> {
    let id = Uuid::new_v4().to_string();
    let created_at = Utc::now().timestamp();
    conn.execute(
        "INSERT INTO execution_traces (id, execution_id, trace_id, subsystem, event_count, duration, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![id, execution_id, trace_id, subsystem, event_count, duration, created_at],
    )?;
    Ok(())
}

/// Persist the planner's PlanningState snapshot (`planning_state`, migration
/// 35; spec Planning chapter "Planner State").
///
/// Live caller: `Planner::persist_planning_state` in
/// `src/planning/engine/planner/mod.rs` (write-through on every plan
/// lifecycle mutation).
pub fn upsert_planning_state(
    conn: &Connection,
    state: &crate::planning::state::PlanningState,
) -> Result<()> {
    let state_json = serde_json::to_string(state)?;
    let updated_at = Utc::now().timestamp();
    conn.execute(
        "INSERT OR REPLACE INTO planning_state (id, state_json, updated_at) \
         VALUES (1, ?1, ?2)",
        params![state_json, updated_at],
    )?;
    Ok(())
}

/// Load the persisted PlanningState snapshot, if one exists.
///
/// Live caller: `Planner::restore_persisted_state` in
/// `src/planning/engine/planner/mod.rs` (startup restore so long-running
/// objectives survive across sessions).
pub fn load_planning_state(
    conn: &Connection,
) -> Result<Option<crate::planning::state::PlanningState>> {
    let mut stmt = conn.prepare("SELECT state_json FROM planning_state WHERE id = 1")?;
    let mut rows = stmt.query([])?;
    match rows.next()? {
        Some(row) => {
            let state_json: String = row.get(0)?;
            let state: crate::planning::state::PlanningState = serde_json::from_str(&state_json)?;
            Ok(Some(state))
        }
        None => Ok(None),
    }
}
