// Objective source type definitions for the CoObOpLoop system.

/// Human input source detail variants (§3.1).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HumanOrigin {
    UserRequest,
    Instruction,
    Correction,
    Project,
    MaintenanceRequest,
    StrategicGoal,
}

/// External opportunity source detail variants (§3.2).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ExternalSource {
    FreelanceJob,
    DevBounty,
    ResearchOpportunity,
    Grant,
    Competition,
    OpenSourceTask,
    AvailableProject,
    HardwareOpportunity,
    UserRequest,
}

/// System-triggered source detail variants (§3.3).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SystemTrigger {
    UnresolvedError,
    FailedTest,
    DetectedBug,
    DegradedPerformance,
    MemoryInconsistency,
    HardwareProblem,
    SoftwareDependencyProblem,
    StaleComponent,
    MissingDocumentation,
    SecurityIssue,
    ReliabilityIssue,
    IncompleteImplementation,
    FailedExperiment,
}

/// Learning-triggered source detail variants (§3.4).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LearningTrigger {
    RepeatedFailure,
    InsufficientUnderstanding,
    RepeatedHumanIntervention,
    CapabilityGap,
}

/// Self-improvement source detail variants (§3.5).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ImprovementTarget {
    ReasoningWorkflow,
    Planning,
    ToolUsage,
    MemoryRetrieval,
    MemoryOrganization,
    ExecutionReliability,
    Testing,
    HardwareUtilization,
    InferencePerformance,
    SoftwareArchitecture,
    ResourceUtilization,
    ErrorDetection,
    RecoveryProcedure,
}

/// Objective source variant types (§3 — 5 core + 4 extensions + Research §11).
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ObjectiveSource {
    HumanOrigin,
    ExternalOpportunity,
    SystemTrigger,
    LearningTarget,
    StrategicObjective,
    ImprovementTarget,
    HardwareUtilization,
    InferencePerformance,
    SoftwareArchitecture,
    Research,
}
