mod admin;
#[cfg(feature = "test-support")]
mod admission;
mod analytics;
mod annotations;
mod assistant;
mod background;
#[cfg(feature = "test-support")]
mod boundaries;
mod catalog;
mod concurrent_analytics;
mod context;
mod correlation;
mod enrichment;
mod events;
mod exact;
mod fixture;
mod ingestion;
mod insights;
mod memory;
mod native;
mod restart;
mod startup;
mod subagents;
mod usage;
mod window;

use fixture::{FIRST, OTHER, SECOND, Service};
use mash_ingest::ingestion::{Command, Upload};
use mash_protocol::shared::protocol;
use reqwest::StatusCode;
