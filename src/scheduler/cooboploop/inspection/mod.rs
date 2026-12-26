// /src/CoObOpLoop/inspection/mod.rs
// Inspection system for the CoObOpLoop system.
// Directory module: splits inspection.rs into target_checks, system_checks, code_checks.

mod code_checks;
mod resource_checks;
mod system_checks;
mod target_checks;

/// Inspection target categories (T8.13).
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum InspectionTarget {
    OperatingSystem,
    Drivers,
    Runtime,
    InferenceEngine,
    McpLayer,
    Libraries,
    Services,
    Configuration,
    Storage,
    Databases,
    Logs,
    SourceCode,
    Tests,
    Dependencies,
    HardwareInterfaces,
}

impl std::fmt::Display for InspectionTarget {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::OperatingSystem => "operating_system",
            Self::Drivers => "drivers",
            Self::Runtime => "runtime",
            Self::InferenceEngine => "inference_engine",
            Self::McpLayer => "mcp_layer",
            Self::Libraries => "libraries",
            Self::Services => "services",
            Self::Configuration => "configuration",
            Self::Storage => "storage",
            Self::Databases => "databases",
            Self::Logs => "logs",
            Self::SourceCode => "source_code",
            Self::Tests => "tests",
            Self::Dependencies => "dependencies",
            Self::HardwareInterfaces => "hardware_interfaces",
        };
        formatter.write_str(name)
    }
}

impl std::str::FromStr for InspectionTarget {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let normalized = value.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        match normalized.as_str() {
            "operating_system" => Ok(Self::OperatingSystem),
            "drivers" => Ok(Self::Drivers),
            "runtime" => Ok(Self::Runtime),
            "inference_engine" => Ok(Self::InferenceEngine),
            "mcp_layer" => Ok(Self::McpLayer),
            "libraries" => Ok(Self::Libraries),
            "services" => Ok(Self::Services),
            "configuration" => Ok(Self::Configuration),
            "storage" => Ok(Self::Storage),
            "databases" => Ok(Self::Databases),
            "logs" => Ok(Self::Logs),
            "source_code" => Ok(Self::SourceCode),
            "tests" => Ok(Self::Tests),
            "dependencies" => Ok(Self::Dependencies),
            "hardware_interfaces" => Ok(Self::HardwareInterfaces),
            _ => Err(format!("Unknown inspection target: {value}")),
        }
    }
}

/// Inspection issue (T8.14).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct InspectionIssue {
    pub target: InspectionTarget,
    pub severity: String,
    pub description: String,
    pub recommended_action: String,
    pub file: Option<String>,
    pub line: Option<u32>,
}

/// Inspector that runs inspections.
pub struct Inspector {
    issues: Vec<InspectionIssue>,
}

impl Inspector {
    pub fn new() -> Self {
        Self { issues: Vec::new() }
    }

    /// Inspect the active operating environment and return detected issues (T8.15).
    ///
    /// G9: when an objective queue is supplied, unused-resource detection
    /// (CoObOpLoop.md §13) runs as part of every scan; its issues flow
    /// through `issues_to_objectives` into the queue like any other finding.
    pub fn scan(
        &mut self,
        objective_queue: Option<&super::queue::ObjectiveQueue>,
    ) -> Vec<InspectionIssue> {
        self.issues.clear();
        system_checks::inspect_operating_system(self);
        system_checks::inspect_runtime(self);
        system_checks::inspect_configuration(self);
        system_checks::inspect_storage_and_database(self);
        system_checks::inspect_checkout_layout(self);
        // T-COO-45: wire remaining inspection targets
        target_checks::inspect_drivers(self);
        target_checks::inspect_inference_engine(self);
        target_checks::inspect_mcp_layer(self);
        target_checks::inspect_libraries(self);
        target_checks::inspect_services(self);
        target_checks::inspect_logs(self);
        target_checks::inspect_hardware_interfaces(self);
        resource_checks::inspect_unused_resources(self, objective_queue);
        code_checks::inspect_tests(self);
        code_checks::inspect_source_code(self);
        code_checks::inspect_dependencies(self);
        self.issues.clone()
    }

    fn record_issue(
        &mut self,
        target: InspectionTarget,
        severity: &str,
        description: String,
        recommended_action: &str,
        file: Option<String>,
        line: Option<u32>,
    ) {
        self.issues.push(InspectionIssue {
            target,
            severity: severity.to_string(),
            description,
            recommended_action: recommended_action.to_string(),
            file,
            line,
        });
    }

    /// Convert a list of inspection issues into AgentGoals (T8.16).
    ///
    /// Uses stable IDs (hash of target + description) so INSERT OR REPLACE
    /// deduplicates instead of creating fresh-UUID goals every cycle.
    pub fn issues_to_objectives(issues: &[InspectionIssue]) -> Vec<super::queue::AgentGoal> {
        use super::queue::{AgentGoal, GoalStatus};
        use super::sources::ObjectiveSource;
        issues
            .iter()
            .map(|issue| {
                let label = issue.target.to_string();
                // Stable ID: hash of target + description ensures the same issue
                // maps to the same goal ID across cycles (bounded queue).
                let stable_hash = {
                    use std::hash::{Hash, Hasher};
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    label.hash(&mut hasher);
                    issue.description.hash(&mut hasher);
                    format!("{:016x}", hasher.finish())
                };
                AgentGoal {
                    id: format!("inspection_{label}_{stable_hash}"),
                    title: format!("Resolve inspection: {} ({})", label, issue.severity),
                    description: format!(
                        "{} Recommended action: {}",
                        issue.description, issue.recommended_action
                    ),
                    status: GoalStatus::Discovered,
                    priority: match issue.severity.to_ascii_lowercase().as_str() {
                        "critical" => 1.0,
                        "high" => 0.9,
                        "medium" => 0.6,
                        "low" => 0.3,
                        _ => 0.2,
                    },
                    source: ObjectiveSource::SystemTrigger,
                    expected_value: 0.5,
                    risk: 0.3,
                    learning_value: 0.4,
                    required_capabilities: Vec::new(),
                    dependencies: Vec::new(),
                    deadline: None,
                    execution_history: Vec::new(),
                    completion_state: None,
                    creation_timestamp: Some(chrono::Utc::now()),
                    last_evaluation: None,
                    ..Default::default()
                }
            })
            .collect()
    }
}

impl Default for Inspector {
    fn default() -> Self {
        Self::new()
    }
}
