//! Native parser contracts independent of the canonical persistence engine.
use crate::parsers::{capture_metadata, parse_claude, parse_codex, stable_id};
use crate::{AppError, ParsedFile, diagnostics, provider::Provider};
use std::{fs, io::Write, path::Path};

mod parsing_tests;
mod retries;
mod snapshots;
