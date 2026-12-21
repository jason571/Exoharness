// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Provider-neutral context policy. HTTP routes and persistence are separate.
mod annual_rows;
mod catalog_context;
mod checkpoint_reads;
mod context;
mod engine;
mod evidence_context;
pub use evidence_context::requires_result_reader;
mod completion_guidance;
mod failure_finalization;
pub use failure_finalization::finalize_tool_failure;
mod initial_discovery;
mod input_correction;
pub use initial_discovery::InitialDiscovery;
mod model_correction;
pub use model_correction::{FailedModel, ModelCorrection};
mod media_context;
mod ports;
mod projection;
mod read_loop;
mod recovery_budget;
mod repair_context;
mod run_budget;
mod sandbox_recovery;
mod service_recovery;
mod skill_context;
mod skill_resources;
mod source_review;
mod state;
mod workflow;
pub use context::text_request;
pub use engine::run;
pub use ports::{Driver, DurableReference, Receipt, ReceiptState};
pub use projection::project_request;
pub use skill_context::{evidence_stage, initial_skill_tools};
pub use state::{
    EnginePolicy, EngineState, PendingCall, RunOutcome, SandboxRecoveryTarget, StopReason,
};
pub use workflow::{workflow_required, workflow_view};
