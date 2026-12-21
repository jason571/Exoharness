// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Provider-neutral model execution. No tools execute in an adapter.
//! HTTP is asynchronous, bounded, cancellable and has exactly one attempt.
mod adapters;
mod diagnostics;
pub mod embedding;
pub mod history_provider;
mod errors;
mod service;
mod visual;
pub use visual::{VisualInput, VisualUrl};
mod streaming;
mod synthesis;
mod transcription;
mod transport;
mod types;
mod validation;
pub use diagnostics::DiagnosticReport;
pub use errors::{ErrorKind, ModelError};
pub use service::model_speech::SpeechModel;
pub use service::{ModelRuntime, RuntimeCapacity, RuntimePolicy};
pub use streaming::TextSink;
pub use synthesis::SynthesizedAudio;
pub use tokio_util::sync::CancellationToken;
pub use transcription::MAX_AUDIO_BYTES;
pub use types::{ChatRequest, Completion, Finish, Message, Tool, ToolCall, ToolChoice, Usage};
