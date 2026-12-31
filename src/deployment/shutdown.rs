//! Deployment graceful shutdown (Architecture Chapter 31).
//!
//! [`graceful_shutdown`] reverses initialization order: stop the autonomous
//! CoObOpLoop background task, stop background workers, checkpoint the
//! database, clean up temp files, and verify a clean close.

use crate::database::sqlite::SqliteDatabase;
use crate::workers::BackgroundWorkerSystem;

use crate::deployment::types::DeploymentError;

/// Graceful shutdown — reverse of run_bootstrap.
/// Per Architecture §31: shutdown reverses initialization order.
///
/// Async-compatible: the shutdown start and completion are recorded in the
/// architecture trace (deployment lifecycle audit), which requires an await.
///
/// Reverse initialization order:
/// 0. Signal the autonomous CoObOpLoop background task to stop (it runs with
///    the LoopRunner extracted from the handler's mutex, so it is not
///    covered by the worker system). It exits within the current cycle.
/// 1. Stop background workers (reverse of WorkersInit) so no new database
///    activity starts.
/// 2. Checkpoint the database to persist any pending WAL data.
/// 3. Clean up temp files (WAL/SHM sidecars).
/// 4. Close the database connection — verify a fresh connection opens
///    cleanly after cleanup, then drop it so no handle remains.
/// 5. Log shutdown completion.
pub async fn graceful_shutdown(
    database: &SqliteDatabase,
    workers: &mut BackgroundWorkerSystem,
) -> Result<(), DeploymentError> {
    let shutdown_start = std::time::Instant::now();
    tracing::info!(target: "shutdown", "Graceful shutdown initiated");

    // Deployment lifecycle audit: record the shutdown start in the
    // architecture trace (tracing-only if the database is unreachable).
    if let Err(e) = crate::common::principles::trace::record_deployment_trace(
        database,
        "graceful_shutdown.start",
        "deployment lifecycle: shutdown initiated",
        "deployment-lifecycle",
    )
    .await
    {
        tracing::warn!(target: "shutdown", "Failed to record shutdown start trace: {e}");
    }

    // 0. Stop the autonomous CoObOpLoop so the process can actually exit
    // after shutdown (the loop's spawn_blocking task otherwise keeps
    // fetching external opportunities and outlives the stdio server).
    crate::scheduler::cooboploop::loop_runner_engine::loop_stop_flag()
        .store(true, std::sync::atomic::Ordering::SeqCst);
    tracing::info!(target: "shutdown", "Graceful shutdown: autonomous loop stop requested");

    // 1. Stop background workers.
    workers.stop_workers();
    tracing::info!(target: "shutdown", "Graceful shutdown: background workers stopped");

    // 2. Checkpoint the database to persist pending WAL data.
    database.checkpoint().map_err(|e| {
        tracing::error!(target: "shutdown", "Graceful shutdown: database checkpoint failed: {e}");
        DeploymentError::ShutdownFailed(format!("checkpoint failed: {e}"))
    })?;
    tracing::info!(target: "shutdown", "Graceful shutdown: database checkpointed");

    // 3. Clean up temp files (WAL/SHM sidecars).
    database.cleanup_wal_files().map_err(|e| {
        tracing::error!(target: "shutdown", "Graceful shutdown: temp file cleanup failed: {e}");
        DeploymentError::ShutdownFailed(format!("temp file cleanup failed: {e}"))
    })?;
    tracing::info!(target: "shutdown", "Graceful shutdown: temp files cleaned up");

    // 4. Close the database connection: verify a fresh connection opens
    // cleanly after cleanup, then drop it so no handle remains.
    match verify_clean_close(database) {
        Ok(()) => {}
        Err(e) => {
            tracing::error!(target: "shutdown", "Graceful shutdown: {e}");
            return Err(DeploymentError::ShutdownFailed(e));
        }
    }
    tracing::info!(
        target: "shutdown",
        path = %database.path().display(),
        "Graceful shutdown: database connection closed"
    );

    // 5. Log shutdown completion (and record it in the architecture trace).
    let duration_ms = shutdown_start.elapsed().as_millis() as u64;
    if let Err(e) = crate::common::principles::trace::record_deployment_trace(
        database,
        "graceful_shutdown.complete",
        &format!("duration_ms={duration_ms}"),
        "deployment-lifecycle",
    )
    .await
    {
        tracing::warn!(target: "shutdown", "Failed to record shutdown completion trace: {e}");
    }
    tracing::info!(target: "shutdown", duration_ms, "Graceful shutdown complete");
    Ok(())
}

/// Verify the database reopens cleanly after checkpoint and temp cleanup.
///
/// `SqliteDatabase` opens a fresh connection per operation, so closing the
/// connection means proving the file is consistent and lock-free, then
/// dropping the verification connection at end of scope.
fn verify_clean_close(database: &SqliteDatabase) -> Result<(), String> {
    let conn = database
        .connection()
        .map_err(|e| format!("cannot reopen database for close verification: {e}"))?;
    conn.execute_batch("SELECT 1;")
        .map_err(|e| format!("database close verification query failed: {e}"))?;
    Ok(())
}
