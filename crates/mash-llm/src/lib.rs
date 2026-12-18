//! Mash's model client: the one way Mash calls a language model. Every
//! request is made by the Mash service with its own key: annotation in the
//! service sends to the model service directly, and the dashboard's requests
//! (Mashy, reflections, interpretations, questions) go to the service's
//! gateway with the machine's credential, which sends them on (`gateway`).
//! Every request is bounded in size and time, is sent once and never
//! retried, and gets no tool that writes, runs commands, reads files or
//! reaches the network; what comes back is untrusted text that the caller
//! validates.
//!
//! An internal crate: its public items are what the rest of the workspace may
//! use, not a supported API.
use mash_model::AppError;
use mash_protocol::shared;
use mash_search::config;

mod checked;
mod client;
mod completion;
pub mod decisions;
pub mod gateway;
pub mod pricing;
pub mod reflection;
pub mod schema;
pub mod spend;
mod structured;
mod transport;
mod wire;

pub use checked::{Observe, Used, Written, exchange, exchange_with_progress};
pub use client::CLIENT;
pub use completion::{section, section_on, stream, stream_on, text};
pub use structured::{
    Endpoint, Failed, Failure, Limits, REASONED_OUT, Reply, streamed as structured_stream,
    structured,
};
pub use transport::{Accounting, Reported, reported};
pub use wire::{Call, Completion, Definition, Function, Message, Tool};
