//! Provider store fixtures shared by parser and service-entry tests.
//! Only the builders that stage store files directly remain: the
//! cursor/grok/copilot-chat builders encoded their stores through the
//! removed Rust readers' own format models, so they went with them
//! (the Python readers' fixtures live in connector-sdk's parity suite).
pub mod codex_store;
pub mod copilot;
pub mod copilot_chat;
pub mod opencode;
