//! Hive's multi-agent orchestrator: seeing and steering the CLI coding agents
//! (Claude Code, Codex, Gemini CLI, ...) running in Hive's terminals.
//!
//! Agent state comes from [`crate::terminal::cli_agent_sessions`], fed by
//! Hive's built-in hooks (see [`crate::agent_hooks`]).

pub mod panel;
pub mod launch;
pub mod launch_modal;
pub mod review;
pub mod review_modal;
pub mod usage;
