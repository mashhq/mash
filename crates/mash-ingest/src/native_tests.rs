//! Native parser contracts independent of the canonical persistence engine.
use crate::parsers::{capture_metadata, parse_claude, parse_codex, stable_id};
use crate::{AppError, ParsedFile, diagnostics, provider::Provider};
use std::{fs, io::Write, path::Path};

mod ancestry;
mod origins;
mod parsing_tests;
mod privacy;
pub(crate) mod queued;
mod replay;
mod retries;
mod snapshots;
mod tools;
