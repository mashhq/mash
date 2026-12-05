use super::*;
use crate::{
    silver::{IndexOptions, index},
    storage::Storage,
};
pub(crate) use mash_silver::antigravity::fixture::*;
use prost::Message;
use rusqlite::{Connection, params};

mod app;
mod mutations;
mod retrieval;

fn source(path: &Path) -> SourceIdentity {
    discover(path).unwrap().remove(0).identity
}
fn chat(path: &Path) -> Chat {
    parse(&source(path)).unwrap().chat.unwrap()
}
fn options(path: &Path) -> IndexOptions {
    IndexOptions {
        providers: [(Provider::Antigravity, vec![path.into()])].into(),
        roots_are_authoritative: true,
        since_days: None,
    }
}
