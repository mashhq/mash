mod analytics;
mod fixture;
mod ingestion;
mod memory;

use fixture::{FIRST, OTHER, SECOND, Service};
use mash_app::shared::protocol;
use mash_silver::ingestion::{Command, Upload};
use reqwest::StatusCode;
