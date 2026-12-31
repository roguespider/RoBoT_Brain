//! Dependency Graph — Per Architecture Appendix A.
//!
//! Dependency validation: topological check that every bootstrap step's
//! declared prerequisites ([`BootstrapStep::dependencies`]) appear earlier in
//! the production step order, plus the database-connection liveness probe.
//! Architecture doc "Initialization Order": "Each subsystem declares
//! dependencies to prevent invalid startup sequences"; "Bootstrap Process":
//! "Each phase must complete successfully before the next begins."

use crate::database::sqlite::SqliteDatabase;
use crate::deployment::types::BootstrapStep;
use anyhow::{Result, anyhow};

/// Validate the bootstrap dependency order and database liveness.
///
/// Two checks, both fatal on failure:
/// 1. Topological order: for every step in `steps`, each dependency declared
///    by [`BootstrapStep::dependencies`] must appear EARLIER in `steps`. A
///    violation (dependency later in the array, or absent) returns an error
///    naming the violating step and the unsatisfied dependency.
/// 2. Database connection liveness: the database must be openable (absorbed
///    from the former stub, which performed this real check).
pub fn validate_dependencies(database: &SqliteDatabase, steps: &[BootstrapStep]) -> Result<()> {
    tracing::debug!(target: "startup", "Validating bootstrap dependency graph...");

    // Database connection liveness (former stub behavior, kept as part of the
    // validation rather than deleted).
    let conn = database.connection()?;
    drop(conn);

    for (index, step) in steps.iter().enumerate() {
        for dependency in step.dependencies() {
            let dependency_position = steps.iter().position(|s| s == dependency);
            let satisfied = matches!(dependency_position, Some(position) if position < index);
            if !satisfied {
                return Err(anyhow!(
                    "bootstrap step order invalid: {} depends on {} which is not initialized before it",
                    step.name(),
                    dependency.name()
                ));
            }
        }
    }

    tracing::info!(
        target: "startup",
        steps = steps.len(),
        "Dependency graph validation complete."
    );
    Ok(())
}
