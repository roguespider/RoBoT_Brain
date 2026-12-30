// src/database/migrations/schema_convergence.rs
// Migration 34 — Schema convergence onto the architecture spec table set.
//
// Closes the remaining drift between the live SQLite schema and the spec:
// - Security domain (Ch. 25 §25.22): identities, permissions, trust_scores,
//   security_policies (capability_grants already exists via the security
//   migration; audit storage exists as security_audits/tool_audits).
// - Evolution domain (Ch. 26 §26.21): evolution_candidates,
//   evolution_evaluations, evolution_history, evolution_promotions — the
//   controlled self-improvement pipeline storage.
// - Trace storage (Ch. 27 §27.10): worker_events, execution_traces —
//   dedicated observability storage alongside cognitive_events and
//   decision_records (cognitive_observability migration).
// - Memory graph: memory_nodes — crate::memory::graph::insert_node writes
//   (id, content, node_type, confidence) but no earlier migration created
//   the table, so every insert failed at runtime ("no such table").
// - Legacy drops: the singular ai_model table (superseded by ai_models +
//   model_usage; data migrated by migration 27 split_ai_model) and the
//   singular architecture_trace table (superseded by architecture_traces +
//   trace_events; data migrated by migration 29
//   split_architecture_trace). Appendix B lists only the plural forms, so
//   the singulars are confirmed superseded and are dropped here, after the
//   data-migrating migrations have run.

use anyhow::Result;
use rusqlite::Connection;

use crate::database::transactions::with_transaction;

/// Run migration 34: converge the live schema onto the spec table set.
///
/// All DDL runs inside a single real transaction
/// ([`crate::database::transactions::with_transaction`]): if any statement
/// fails, every change in this migration is rolled back and the migration
/// version stays at its previous value, so the next startup retries cleanly.
pub fn run(conn: &Connection) -> Result<()> {
    with_transaction(conn, |tx| {
        tx.execute_batch(
            "
            -- Security and trust domain (Ch. 25 §25.22).
            CREATE TABLE IF NOT EXISTS identities (
                id TEXT PRIMARY KEY NOT NULL,
                actor_type TEXT NOT NULL,
                display_name TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_identities_actor_type ON identities(actor_type);

            CREATE TABLE IF NOT EXISTS permissions (
                id TEXT PRIMARY KEY NOT NULL,
                identity_id TEXT NOT NULL REFERENCES identities(id),
                permission TEXT NOT NULL,
                allowed INTEGER NOT NULL DEFAULT 1,
                created_at INTEGER NOT NULL,
                UNIQUE(identity_id, permission)
            );

            CREATE INDEX IF NOT EXISTS idx_permissions_identity ON permissions(identity_id);

            CREATE TABLE IF NOT EXISTS trust_scores (
                id TEXT PRIMARY KEY NOT NULL,
                subject_id TEXT NOT NULL,
                trust_dimension TEXT NOT NULL,
                score REAL NOT NULL DEFAULT 0.5 CHECK(score >= 0.0 AND score <= 1.0),
                updated_at INTEGER NOT NULL,
                UNIQUE(subject_id, trust_dimension)
            );

            CREATE INDEX IF NOT EXISTS idx_trust_scores_subject ON trust_scores(subject_id);

            CREATE TABLE IF NOT EXISTS security_policies (
                id TEXT PRIMARY KEY NOT NULL,
                policy_name TEXT NOT NULL UNIQUE,
                description TEXT NOT NULL DEFAULT '',
                enforcement TEXT NOT NULL DEFAULT 'enforce'
                    CHECK(enforcement IN ('enforce', 'audit', 'disabled')),
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );

            -- Evolution domain (Ch. 26 §26.21): the controlled
            -- self-improvement pipeline (candidates, evaluations, history,
            -- promotions).
            CREATE TABLE IF NOT EXISTS evolution_candidates (
                id TEXT PRIMARY KEY NOT NULL,
                title TEXT NOT NULL,
                current_state TEXT NOT NULL DEFAULT '',
                proposed_change TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL DEFAULT 'proposed'
                    CHECK(status IN ('proposed', 'testing', 'evaluation',
                                    'accepted', 'rejected', 'archived')),
                evidence TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_evolution_candidates_status
                ON evolution_candidates(status);

            CREATE TABLE IF NOT EXISTS evolution_evaluations (
                id TEXT PRIMARY KEY NOT NULL,
                candidate_id TEXT NOT NULL REFERENCES evolution_candidates(id),
                evaluation TEXT NOT NULL DEFAULT '',
                result TEXT NOT NULL DEFAULT '',
                confidence REAL NOT NULL DEFAULT 0.5
                    CHECK(confidence >= 0.0 AND confidence <= 1.0),
                evaluated_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_evolution_evaluations_candidate
                ON evolution_evaluations(candidate_id);

            CREATE TABLE IF NOT EXISTS evolution_history (
                id TEXT PRIMARY KEY NOT NULL,
                candidate_id TEXT NOT NULL DEFAULT '',
                change_summary TEXT NOT NULL,
                outcome TEXT NOT NULL DEFAULT '',
                recorded_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_evolution_history_candidate
                ON evolution_history(candidate_id);

            CREATE TABLE IF NOT EXISTS evolution_promotions (
                id TEXT PRIMARY KEY NOT NULL,
                candidate_id TEXT NOT NULL DEFAULT '',
                promotion_type TEXT NOT NULL,
                approved INTEGER NOT NULL DEFAULT 0,
                promoted_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_evolution_promotions_candidate
                ON evolution_promotions(candidate_id);

            -- Trace storage (Ch. 27 §27.10): worker events and execution
            -- traces, alongside the cognitive_events and decision_records
            -- tables created by the cognitive_observability migration.
            CREATE TABLE IF NOT EXISTS worker_events (
                id TEXT PRIMARY KEY NOT NULL,
                worker_name TEXT NOT NULL,
                event_type TEXT NOT NULL,
                correlation_id TEXT NOT NULL DEFAULT '',
                payload TEXT NOT NULL DEFAULT '{}',
                timestamp INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_worker_events_worker ON worker_events(worker_name);
            CREATE INDEX IF NOT EXISTS idx_worker_events_timestamp ON worker_events(timestamp);

            CREATE TABLE IF NOT EXISTS execution_traces (
                id TEXT PRIMARY KEY NOT NULL,
                execution_id TEXT NOT NULL,
                trace_id TEXT NOT NULL DEFAULT '',
                subsystem TEXT NOT NULL DEFAULT '',
                event_count INTEGER NOT NULL DEFAULT 0,
                duration INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_execution_traces_execution
                ON execution_traces(execution_id);
            CREATE INDEX IF NOT EXISTS idx_execution_traces_created
                ON execution_traces(created_at);

            -- Memory graph nodes: the table crate::memory::graph::insert_node
            -- writes to. Column order and names match its INSERT exactly
            -- (id, content, node_type, confidence).
            -- Live writer: src/memory/graph.rs:35 (insert_node, from src/knowledge/extraction.rs apply_extractions)
            CREATE TABLE IF NOT EXISTS memory_nodes (
                id TEXT PRIMARY KEY NOT NULL,
                content TEXT NOT NULL,
                node_type TEXT NOT NULL DEFAULT 'concept',
                confidence REAL NOT NULL DEFAULT 0.5
            );

            CREATE INDEX IF NOT EXISTS idx_memory_nodes_type ON memory_nodes(node_type);

            -- Legacy singular tables, superseded by their plural
            -- replacements (data already migrated by migrations 27 and 29,
            -- which run before this one). Appendix B lists only the plural
            -- forms; no foreign key references either singular table.
            DROP TABLE IF EXISTS ai_model;
            DROP TABLE IF EXISTS architecture_trace;
            ",
        )?;
        Ok(())
    })
}
