//! Mash's model client: the one way Mash calls a language model, used by
//! Mashy in the dashboard and by annotation in the service. Every request
//! goes to a service the person configured, is bounded in size and time,
//! is sent once and never retried, and gets no tool that writes, runs
//! commands, reads files or reaches the network; what comes back is
//! untrusted text that the caller validates.
mod checked;
mod client;
mod completion;
pub mod pricing;
pub mod schema;
pub mod spend;
mod structured;
mod transport;
mod wire;

pub use checked::{Used, Written, exchange};
pub use client::CLIENT;
pub use completion::{section, stream, text};
pub use structured::{Endpoint, Failed, Failure, Limits, Reply, structured};
pub use transport::Accounting;
pub use wire::{Call, Completion, Definition, Function, Message, Tool};
