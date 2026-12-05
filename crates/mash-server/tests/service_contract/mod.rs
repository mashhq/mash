mod analytics;
mod catalog;
mod context;
mod events;
mod exact;
mod fixture;
mod ingestion;
mod memory;
mod native;

use fixture::{FIRST, OTHER, SECOND, Service};
use mash_app::shared::protocol;
use mash_silver::ingestion::{Command, Upload};
use reqwest::StatusCode;
