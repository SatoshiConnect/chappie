//! CHAPPIE local control host — Rust implementation for macOS, Linux and Windows.
//!
//! Fail-closed policy, durable journals, approval ledger, scoped local actions,
//! startup recovery, verification probes and Mission 1 experience memory.

pub mod action_verifier;
pub mod approval_broker;
pub mod approval_dialog;
pub mod audit_log;
pub mod audited_broker;
pub mod broker_session;
pub mod chappie_core;
pub mod command_parser;
pub mod doctor;
pub mod durable_broker;
pub mod emergency_stop;
pub mod experience;
pub mod instance_lock;
pub mod journal;
pub mod launch_verifier;
pub mod local_agent;
pub mod local_control;
/// Backwards-compatible name for the approval dialog module.
pub mod mac_approval {
    pub use crate::approval_dialog::*;
}
pub mod mission1;
pub mod proposal_protocol;
pub mod recovery;
pub mod risk;
pub mod session_recovery;
pub mod tool_gateway;
pub mod util;
