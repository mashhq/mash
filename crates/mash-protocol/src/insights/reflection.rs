//! Shared reflection facts, writeups and numerical-runtime wire leaves.
//! Reading history, scoped requests, configuration and inference stay with callers.
mod icons;
pub mod memory;
mod scores;
mod types;
pub mod writeup;

pub use icons::Slot;
pub use memory::*;
pub use scores::*;
pub use types::*;
pub use writeup::*;

#[cfg(test)]
mod tests;
