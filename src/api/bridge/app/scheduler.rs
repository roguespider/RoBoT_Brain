// src/bridge/app/scheduler.rs
//! Scheduler setup and task handler registration

use std::sync::Arc;
use std::sync::Mutex;

use anyhow::Result;

use crate::database::sqlite::SqliteDatabase;
use crate::experience::evolution::EvolutionEngine;
use crate::experience::hypothesis::HypothesisEngine;
use crate::experience::metrics::MetricsCollector;
use crate::experience::reflection::ReflectionEngine;
use crate::experience::scheduler::{Scheduler, TaskSchedule, TaskType};
use crate::memory::MemoryRetrieval;

/// Setup background task scheduler with default tasks.
pub async fn setup_scheduler(database: Arc<SqliteDatabase>) -> Result<Arc<Scheduler>> {
    let scheduler = Arc::new(Scheduler::new(database));

    // Schedule periodic reflection (every 30 minutes)
    scheduler
        .create_task(
            "periodic_reflection",
            TaskType::Reflection,
            TaskSchedule::Interval { seconds: 1800 },
        )
        .await?;

    // Schedule hypothesis evaluation (every hour)
    scheduler
        .create_task(
            "hypothesis_evaluation",
            TaskType::HypothesisEvaluation,
            TaskSchedule::Interval { seconds: 3600 },
        )
        .await?;

    // Schedule metrics collection (every 5 minutes)
    scheduler
        .create_task(
            "metrics_collection",
            TaskType::MetricsCollection,
            TaskSchedule::Interval { seconds: 300 },
        )
        .await?;

    // Schedule evolution maintenance (every day at midnight)
    scheduler
        .create_task(
            "evolution_maintenance",
            TaskType::EvolutionMaintenance,
            TaskSchedule::Daily { hour: 0, minute: 0 },
        )
        .await?;

    // Schedule memory consolidation (every hour)
    scheduler
        .create_task(
            "memory_consolidation",
            TaskType::MemoryConsolidation,
            TaskSchedule::Interval { seconds: 3600 },
        )
        .await?;

    // Schedule memory checkpoint (every 15 minutes)
    // Per Architecture §6.3: SQLite is the persistence layer
    scheduler
        .create_task(
            "memory_checkpoint",
            TaskType::MemoryCheckpoint,
            TaskSchedule::Interval { seconds: 900 },
        )
        .await?;

    // Schedule learning coordinator maintenance (every 2 hours)
    // Per Architecture §9: drives generalization, transfer learning and decay.
    scheduler
        .create_task(
            "learning_maintenance",
            TaskType::LearningMaintenance,
            TaskSchedule::Interval { seconds: 7200 },
        )
        .await?;

    // Schedule reputation decay (daily)
    // Per Architecture §12: stale trust loses weight over time; the handler
    // applies time-based decay to every tracked reputation and persists it.
    scheduler
        .create_task(
            "reputation_decay",
            TaskType::ReputationDecay,
            TaskSchedule::Interval { seconds: 86400 },
        )
        .await?;

    Ok(scheduler)
}

/// Reflection task cycles between continuous validation runs.
///
/// The reflection task fires every 30 minutes; running the Chapter 30
/// continuous validation pipeline (§30.24) on every second cycle gives a
/// production validation cadence of roughly one hour.
const CONTINUOUS_VALIDATION_EVERY_N_CYCLES: u64 = 2;

/// Importance below which a persisted memory is treated as low-value and
/// pruned during memory consolidation.
const PRUNE_IMPORTANCE_THRESHOLD: f32 = 0.3;

/// Maximum age of a persisted memory before it is pruned, in seconds
/// (90 days).
const PRUNE_MAX_AGE_SECS: u64 = 90 * 86400;

/// Grouped subsystem handles for registering scheduler task handlers.
pub struct SchedulerTaskSystems {
    pub scheduler: Arc<Scheduler>,
    pub memory_retrieval: Arc<MemoryRetrieval>,
    pub reflection_engine: Arc<ReflectionEngine>,
    pub hypothesis_engine: Arc<Mutex<HypothesisEngine>>,
    pub evolution_engine: Arc<EvolutionEngine>,
    pub metrics: Arc<MetricsCollector>,
    pub database: Arc<SqliteDatabase>,
    pub learning_coordinator:
        Arc<crate::experience::integration::learning_coordinator::LearningCoordinator>,
    pub memory_hierarchy: Arc<Mutex<crate::memory::hierarchy::MemoryHierarchy>>,
    pub confidence_system: Arc<Mutex<crate::memory::ConfidenceSystem>>,
}

/// Register task handlers for the scheduler
pub async fn register_task_handlers(systems: SchedulerTaskSystems) {
    use crate::experience::scheduler::TaskType;

    let SchedulerTaskSystems {
        scheduler,
        memory_retrieval,
        reflection_engine,
        hypothesis_engine,
        evolution_engine,
        metrics,
        database,
        learning_coordinator,
        memory_hierarchy,
        confidence_system,
    } = systems;

    // Reflection task handler - analyzes recent experiences for patterns and
    // drives the ReflectionPipeline (Architecture §10: experience → insight).
    let reflection_engine_clone = reflection_engine.clone();
    let database_reflect = database.clone();
    // Cycle counter for the periodic continuous validation step (§30.24):
    // the handler fires on every reflection cycle, and the validator runs
    // on every CONTINUOUS_VALIDATION_EVERY_N_CYCLES-th cycle.
    let continuous_validation_cycles = Arc::new(std::sync::atomic::AtomicU64::new(0));
    scheduler
        .register_handler(
            TaskType::Reflection,
            Box::new(move || {
                let reflection_engine = reflection_engine_clone.clone();
                let database = database_reflect.clone();
                let continuous_validation_cycles = continuous_validation_cycles.clone();
                Box::pin(async move {
                    tracing::info!("Executing scheduled reflection task");

                    // Load recent experiences from database
                    let experiences = match database.connection() {
                        Ok(c) => {
                            crate::database::queries::list_experiences(&c, 100).unwrap_or_default()
                        }
                        Err(e) => {
                            tracing::warn!("Could not open DB for reflection: {}", e);
                            Vec::new()
                        }
                    };

                    // Drive the full ReflectionPipeline over the most recent
                    // experience (bounded to one per cycle so the task stays
                    // cheap) — this exercises process() and its helper chain.
                    if let Some(latest) = experiences.first() {
                        let bus = std::sync::Arc::new(crate::experience::bus::ExperienceBus::new());
                        let pipeline = crate::experience::integration::reflection_pipeline::
                            ReflectionPipeline::new(reflection_engine.clone(), bus);
                        match pipeline.process(latest).await {
                            Ok(Some(reflection)) => {
                                tracing::info!(
                                    "Pipeline reflection generated: {} ({:?})",
                                    reflection.id,
                                    reflection.status
                                );
                            }
                            Ok(None) => {
                                tracing::debug!("Pipeline produced no reflection this cycle");
                            }
                            Err(e) => {
                                tracing::warn!("Reflection pipeline failed: {}", e);
                            }
                        }
                    }

                    if experiences.len() >= 3 {
                        // Analyze experiences for patterns
                        match reflection_engine.analyze_experiences(&experiences).await {
                            Ok(report) => {
                                tracing::info!(
                                    "Reflection analysis complete: {} patterns, {} themes, confidence {:.2}, {} recommendations (first: {:?})",
                                    report.patterns.len(),
                                    report.themes.len(),
                                    report.confidence,
                                    report.recommendations.len(),
                                    report.recommendations.first()
                                );
                            }
                            Err(e) => {
                                tracing::error!("Reflection analysis failed: {}", e);
                            }
                        }
                    }

                    // Archive old reflections
                    let archived = reflection_engine.archive_old(30).await.unwrap_or(0);
                    if archived > 0 {
                        tracing::info!("Archived {} old reflections", archived);
                    }

                    // Continuous validation (Architecture §30.24): run the
                    // validation pipeline every Nth reflection cycle so it
                    // runs in production, not only via MCP.
                    let cycle_no = continuous_validation_cycles
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                        + 1;
                    if cycle_no.is_multiple_of(CONTINUOUS_VALIDATION_EVERY_N_CYCLES) {
                        let engine = Arc::new(crate::testing::ValidationEngine::new(
                            database.clone(),
                        ));
                        let validator = crate::testing::ContinuousValidator::new(engine);
                        match validator.run_cycle() {
                            Ok(report) => {
                                tracing::info!(
                                    "Continuous validation cycle {}: {} checks, {} issues detected, {} candidates created, {} new failures",
                                    report.cycles_since_start,
                                    report.checks_run,
                                    report.issues_detected,
                                    report.candidates_created,
                                    report.failures.len()
                                );
                            }
                            Err(e) => {
                                tracing::warn!(
                                    "Continuous validation cycle {cycle_no} failed: {e}"
                                );
                            }
                        }
                    }

                    Ok(())
                })
            }),
        )
        .await;

    // Hypothesis evaluation handler - evaluates and updates hypothesis confidence
    let hypothesis_engine_clone = hypothesis_engine.clone();
    scheduler
        .register_handler(
            TaskType::HypothesisEvaluation,
            Box::new(move || {
                let hypothesis_engine = hypothesis_engine_clone.clone();
                Box::pin(async move {
                    tracing::info!("Executing scheduled hypothesis evaluation");

                    // Perform hypothesis maintenance
                    let engine_result = hypothesis_engine.lock();
                    match engine_result {
                        Ok(mut engine) => {
                            if let Err(e) = engine.maintenance() {
                                tracing::error!("Hypothesis evaluation failed: {}", e);
                            }
                        }
                        Err(poisoned) => {
                            tracing::error!("Hypothesis engine mutex poisoned");
                            if let Err(e) = poisoned.into_inner().maintenance() {
                                tracing::error!(
                                    "Hypothesis evaluation failed on recovered mutex: {}",
                                    e
                                );
                            }
                        }
                    }

                    Ok(())
                })
            }),
        )
        .await;

    // Metrics collection handler - aggregates and reports metrics
    let metrics_clone = metrics.clone();
    scheduler
        .register_handler(
            TaskType::MetricsCollection,
            Box::new(move || {
                let metrics = metrics_clone.clone();
                Box::pin(async move {
                    tracing::debug!("Executing scheduled metrics collection");

                    // Get metrics summary
                    let summary = metrics.summary().await;
                    tracing::debug!(
                        "Metrics: {} counters, {} gauges, {} metrics tracked",
                        summary.counters.len(),
                        summary.gauges.len(),
                        summary.metrics.len()
                    );

                    // Clear old metrics (older than 24 hours)
                    metrics.clear_old(24).await;

                    Ok(())
                })
            }),
        )
        .await;

    // Evolution maintenance handler - promotes/demotes behaviors based on performance
    let evolution_engine_clone = evolution_engine.clone();
    scheduler
        .register_handler(
            TaskType::EvolutionMaintenance,
            Box::new(move || {
                let evolution_engine = evolution_engine_clone.clone();
                Box::pin(async move {
                    tracing::info!("Executing scheduled evolution maintenance");

                    // Evaluate and maintain all behaviors for promotion/demotion
                    match evolution_engine.evaluate_and_maintain().await {
                        Ok(summary) => {
                            tracing::info!(
                                "Evolution maintenance: {} total, {} promoted, {} deprecated, {} integrated",
                                summary.total_behaviors,
                                summary.promoted,
                                summary.deprecated,
                                summary.integrated
                            );
                        }
                        Err(e) => {
                            tracing::error!("Evolution maintenance failed: {}", e);
                        }
                    }

                    // Archive deprecated behaviors
                    let archived = evolution_engine.archive_deprecated().await.unwrap_or(0);
                    if archived > 0 {
                        tracing::info!("Archived {} deprecated behaviors", archived);
                    }

                    Ok(())
                })
            }),
        )
        .await;

    // Exploration analysis handler - analyzes exploration results and patterns
    scheduler
        .register_handler(
            TaskType::ExplorationAnalysis,
            Box::new(|| {
                Box::pin(async move {
                    tracing::debug!("Executing scheduled exploration analysis");

                    // Exploration analysis would analyze exploration results
                    // For now, log that the task executed
                    tracing::debug!("Exploration analysis completed");

                    Ok(())
                })
            }),
        )
        .await;

    // Cleanup handler - removes old/stale data
    scheduler
        .register_handler(
            TaskType::Cleanup,
            Box::new(move || {
                Box::pin(async move {
                    tracing::info!("Executing scheduled cleanup");

                    // Clean up old events from database
                    let cutoff = chrono::Utc::now() - chrono::Duration::days(7);

                    // This would call cleanup queries if implemented
                    tracing::info!("Cleanup task executed (older than {})", cutoff);

                    Ok(())
                })
            }),
        )
        .await;

    // Reputation decay handler - applies time-based reputation decay through
    // the single reputation store (Architecture §12: stale trust loses weight,
    // 0.001/day).
    let database_reput = database.clone();
    scheduler
        .register_handler(
            TaskType::ReputationDecay,
            Box::new(move || {
                let database = database_reput.clone();
                Box::pin(async move {
                    tracing::debug!("Executing scheduled reputation decay");

                    let store =
                        crate::experience::reputation::store::ReputationStore::new(database);
                    match store.decay_all() {
                        Ok(changed) => {
                            if changed > 0 {
                                tracing::debug!("Applied decay to {} reputations", changed);
                            }
                        }
                        Err(e) => {
                            tracing::warn!("Reputation decay sweep failed: {}", e);
                        }
                    }

                    Ok(())
                })
            }),
        )
        .await;

    // Memory consolidation handler
    // Per Architecture §6.3: Consolidates Working Memory to Permanent Memory
    // Per Architecture §14: Memory Hierarchy promotes records based on access/confidence
    // Per Architecture §19: Confidence scores decay over time
    let memory_retrieval_clone = memory_retrieval.clone();
    let database_clone = database.clone();
    let hierarchy_clone = memory_hierarchy.clone();
    let confidence_clone = confidence_system.clone();
    scheduler
        .register_handler(
            TaskType::MemoryConsolidation,
            Box::new(move || {
                let memory_retrieval = memory_retrieval_clone.clone();
                let database = database_clone.clone();
                let hierarchy = hierarchy_clone.clone();
                let confidence = confidence_clone.clone();
                Box::pin(async move {
                    tracing::info!("Executing scheduled memory consolidation");

                    // Consolidate between in-memory caches (Architecture §6.3)
                    let stats = memory_retrieval.consolidate().await;
                    tracing::info!(
                        "Memory consolidation complete: {} promoted, {} archived, {} deleted, {} kept",
                        stats.promoted, stats.archived, stats.deleted, stats.kept
                    );

                    // Run memory hierarchy promotion (Architecture §14)
                    if let Ok(mut h) = hierarchy.lock() {
                        let promoted = crate::memory::hierarchy::restructure_hierarchy(&mut h);
                        tracing::info!(
                            "Memory hierarchy restructuring complete: {} records promoted",
                            promoted
                        );
                    } else {
                        tracing::warn!("Memory hierarchy lock poisoned");
                    }

                    // Apply confidence decay (Architecture §19)
                    if let Ok(mut cs) = confidence.lock() {
                        let decayed = cs.confidence_decay(0.001, 3600);
                        tracing::info!(
                            "Confidence decay applied: {} scores decayed",
                            decayed
                        );
                    } else {
                        tracing::warn!("Confidence system lock poisoned");
                    }

                    // Contradiction sweep (Architecture §8.5): detect conflicts
                    // between permanent memories; losing items are penalized in
                    // the confidence system via confidence-weighted voting.
                    let resolved = crate::workers::KnowledgeGraphWorker::sweep_contradictions(
                        &memory_retrieval, &confidence,
                    )
                    .await;
                    if resolved > 0 {
                        tracing::info!(
                            "Contradiction sweep resolved {} items via confidence voting",
                            resolved
                        );
                    }

                    // Checkpoint caches to database for persistence
                    if let Err(e) = memory_retrieval.checkpoint_to_database(&database).await {
                        tracing::error!("Failed to checkpoint memories to database: {}", e);
                    }

                    // Prune low-value and aged rows from the persisted memory
                    // store (Architecture §17.5 memory lifecycle). Targets the
                    // same `memories` table the checkpoint just wrote.
                    match database.connection() {
                        Ok(conn) => {
                            let now_ts = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|elapsed| elapsed.as_secs() as i64)
                                .unwrap_or_default();
                            match crate::memory::prune::prune(
                                &conn,
                                PRUNE_IMPORTANCE_THRESHOLD,
                                PRUNE_MAX_AGE_SECS,
                                now_ts,
                            ) {
                                Ok(deleted) => {
                                    if deleted > 0 {
                                        tracing::info!(
                                            "Memory prune removed {} low-value or aged memories",
                                            deleted
                                        );
                                    }
                                }
                                Err(e) => {
                                    tracing::warn!("Memory prune failed: {}", e);
                                }
                            }
                        }
                        Err(e) => {
                            tracing::warn!("Memory prune skipped, no database connection: {}", e);
                        }
                    }

                    Ok(())
                })
            }),
        )
        .await;

    // Memory checkpoint handler
    // Per Architecture §6.3: Checkpoint in-memory caches to SQLite
    let memory_retrieval_checkpoint = memory_retrieval.clone();
    let database_checkpoint = database.clone();
    scheduler
        .register_handler(
            TaskType::MemoryCheckpoint,
            Box::new(move || {
                let memory_retrieval = memory_retrieval_checkpoint.clone();
                let database = database_checkpoint.clone();
                Box::pin(async move {
                    tracing::debug!("Executing scheduled memory checkpoint");

                    // Checkpoint caches to database for persistence
                    if let Err(e) = memory_retrieval.checkpoint_to_database(&database).await {
                        tracing::error!("Failed to checkpoint memories to database: {}", e);
                        return Err(e);
                    }

                    tracing::debug!("Memory checkpoint completed successfully");
                    Ok(())
                })
            }),
        )
        .await;

    // Learning coordinator maintenance handler - runs generalization, transfer
    // learning and decay across the learning pipeline (Architecture §9).
    let learning_coordinator_clone = learning_coordinator.clone();
    let database_learning = database.clone();
    let planner_metrics = metrics.clone();
    scheduler
        .register_handler(
            TaskType::LearningMaintenance,
            Box::new(move || {
                let coordinator = learning_coordinator_clone.clone();
                let database = database_learning.clone();
                let planner = crate::planning::engine::Planner::new(planner_metrics.clone());
                Box::pin(async move {
                    tracing::info!("Executing scheduled learning maintenance");

                    match coordinator.run_maintenance().await {
                        Ok(stats) => {
                            tracing::info!(
                                "Learning maintenance complete: {} hypotheses decayed, {} explorations archived, {} knowledge consolidated",
                                stats.hypotheses_decayed,
                                stats.explorations_archived,
                                stats.knowledge_consolidated
                            );
                        }
                        Err(e) => {
                            tracing::error!("Learning maintenance failed: {}", e);
                        }
                    }

                    // Exercise the advanced planning API (informed plans,
                    // action selection, replanning, policy) so it stays wired
                    // into production (Architecture §5.7, §2.8).
                    if let Err(e) = planner.maintenance().await {
                        tracing::warn!("Planner maintenance failed: {}", e);
                    }

                    // Process recent experiences through the full learning
                    // pipeline (Architecture §9: Experience → Reflection →
                    // Hypothesis → Validation → Knowledge → Reputation).
                    let conn = database.connection();
                    let recent: Vec<crate::experience::types::Experience> = match conn {
                        Ok(c) => {
                            crate::database::queries::list_experiences(&c, 20).unwrap_or_default()
                        }
                        Err(e) => {
                            tracing::warn!("Could not open DB for learning processing: {}", e);
                            Vec::new()
                        }
                    };
                    // Extract common patterns across recent experiences
                    // (Architecture §9: generalization).
                    let patterns = coordinator.extract_patterns(&recent);
                    if !patterns.is_empty() {
                        tracing::info!(
                            "Extracted {} common patterns from recent experiences",
                            patterns.len()
                        );
                        for pattern in &patterns {
                            tracing::debug!(
                                "Pattern [{:?}] ({} sources, confidence {:.2}): {}",
                                pattern.pattern_type,
                                pattern.source_experience_count,
                                pattern.confidence,
                                pattern.description
                            );
                        }
                    }

                    for experience in &recent {
                        // Route by pre-score: high-value experiences go through
                        // the full pipeline (knowledge promotion + reinforcement);
                        // the rest use the lightweight scoring/reflection path
                        // (Architecture §9: effort proportional to signal).
                        let is_high_value = experience
                            .score
                            .as_ref()
                            .map(|s| s.importance >= 0.8)
                            .unwrap_or(false);
                        let result = if is_high_value {
                            coordinator.process_experience_full(experience).await
                        } else {
                            coordinator.process_experience(experience).await
                        };
                        match result {
                            Ok(result) => {
                                tracing::debug!(
                                    "Processed experience {} via learning pipeline (score {:.2}, {} hypotheses, knowledge={:?})",
                                    result.experience_id,
                                    result.score,
                                    result.hypothesis_ids.len(),
                                    result.knowledge_id
                                );
                                // Validate any hypotheses generated for this experience.
                                for hypothesis_id in &result.hypothesis_ids {
                                    match coordinator.validate_hypothesis(hypothesis_id).await {
                                        Ok(validation) => {
                                            tracing::debug!(
                                                "Hypothesis {} validation: is_valid={}, confidence={:.2}, promoted={}",
                                                validation.hypothesis_id,
                                                validation.is_valid,
                                                validation.confidence,
                                                validation.promoted_to_knowledge
                                            );
                                            if validation.promoted_to_knowledge {
                                                tracing::info!(
                                                    "Hypothesis {} promoted to knowledge",
                                                    validation.hypothesis_id
                                                );
                                            }
                                        }
                                        Err(e) => {
                                            tracing::warn!(
                                                "Hypothesis validation failed for {}: {}",
                                                hypothesis_id,
                                                e
                                            );
                                        }
                                    }
                                }
                            }
                            Err(e) => {
                                tracing::warn!(
                                    "Learning pipeline failed for experience {}: {}",
                                    experience.id,
                                    e
                                );
                            }
                        }
                    }

                    let stats = coordinator.get_stats().await;

                    // Complete any explorations whose hypothesis was validated
                    // or rejected during this pass (Architecture §4.06: the
                    // exploration lifecycle follows the hypothesis lifecycle).
                    let mut completed_count = 0usize;
                    for experience in &recent {
                        if experience.score.as_ref().map(|s| s.confidence).unwrap_or(0.0) >= 0.75
                            && let Some(ref hypothesis_ref) =
                                experience.context.related_hypothesis
                        {
                            // Find active explorations linked to this
                            // hypothesis via the coordinator's stats probe.
                            if coordinator.complete_exploration(hypothesis_ref).await.is_ok() {
                                completed_count += 1;
                            }
                        }
                    }

                    // Exercise the reputation accessors (Architecture §12):
                    // update reputation for the most recent high-value
                    // experience, then read back a tracked source's score.
                    if let Some(latest) = recent.first() {
                        match coordinator.update_reputation(latest).await {
                            Ok(()) => {
                                if let Some(source) = &latest.context.source {
                                    let score = coordinator.get_reputation(source).await;
                                    tracing::debug!(
                                        "Reputation updated for {}: score={:?}",
                                        source,
                                        score
                                    );
                                }
                            }
                            Err(e) => {
                                tracing::debug!("Reputation update skipped: {}", e);
                            }
                        }
                    }

                    tracing::info!(
                        "Learning coordinator stats: {} reflections, {} insights ({} trusted), {} patterns, {} reputations, {} explorations, {} completed",
                        stats.total_reflections,
                        stats.total_insights,
                        stats.trusted_insights,
                        stats.total_patterns,
                        stats.active_reputations,
                        stats.active_explorations,
                        completed_count
                    );

                    Ok(())
                })
            }),
        )
        .await;

    tracing::info!("Registered {} task handlers", 10);
}
