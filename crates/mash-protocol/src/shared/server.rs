//! What the shared server and its clients both read: its node
//! configuration, enrollment, reports and the hub that announces what a
//! publication changed. The store that commits canonical history and synchronizes views
//! is `mash_history::store`; the HTTP service over them is `mash-server`.
pub mod admin;
pub mod configuration;
pub mod deployment;
pub mod enrollment;
pub mod events;
pub mod report;
pub mod status;

pub use crate::views::scope::Scope as Identity;
