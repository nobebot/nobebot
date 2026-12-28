//! Running a coding agent and talking to it.

pub mod acp;
mod antigravity;
pub mod approvals;
pub mod claude;
pub mod codex;
pub mod engine;
mod opencode;
pub mod opencode_inputs;
mod opencode_project;
pub mod options;
pub mod process;
pub mod program;
pub mod solo;
pub mod test_command;

pub use program::ApiError;
