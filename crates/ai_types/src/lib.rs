//! Pure, dependency-light AI model types shared across Hive crates.
//!
//! This crate sits below `hive_terminal` and `ai` in the dependency graph, so
//! it must not depend on any workspace crate above `hive_core`. Keep the
//! contents limited to IDs, small enums, and small serializable structs.

mod agent;
mod ambient_agent;
mod execution_context;

pub use agent::{
    AIAgentActionId, AIConversationId, EntrypointType, PassiveSuggestionTriggerType, TaskId,
};
pub use ambient_agent::{AmbientAgentTaskId, ParseAmbientAgentTaskIdError};
pub use execution_context::{HiveAiExecutionContext, HiveAiOsContext};
