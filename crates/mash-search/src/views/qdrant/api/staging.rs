//! Bound staged writes by their actual encoded size, retaining completed-write semantics.
use super::{Client, Point, grpc};
use crate::AppError;
use prost::Message;
use serde::Serialize;

const MAX_POINTS: usize = 4096;
const TARGET_BYTES: usize = 16 * 1024 * 1024;
const MAX_POINT_BYTES: usize = grpc::MAX_REQUEST_BYTES - 1024;
const _: () = assert!(TARGET_BYTES <= MAX_POINT_BYTES);

pub(in crate::views::qdrant) struct StagingBatch {
    points: Vec<qdrant_client::qdrant::PointStruct>,
    bytes: usize,
    wait: bool,
    #[cfg(test)]
    limits: Option<(usize, usize)>,
}

impl Default for StagingBatch {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            bytes: 0,
            wait: true,
            #[cfg(test)]
            limits: None,
        }
    }
}

impl StagingBatch {
    fn limits(&self) -> (usize, usize) {
        #[cfg(test)]
        if let Some(limits) = self.limits {
            return limits;
        }
        (MAX_POINTS, TARGET_BYTES)
    }

    pub(in crate::views::qdrant) fn set_wait(&mut self, wait: bool) {
        self.wait = wait;
    }

    pub(in crate::views::qdrant) async fn push<P: Serialize>(
        &mut self,
        client: &Client,
        collection: &str,
        point: Point<P>,
    ) -> Result<(), AppError> {
        let point = grpc::point(&point)?;
        let encoded = point.encoded_len();
        // Each repeated point includes its protobuf field tag and length prefix.
        let bytes = 1 + prost::length_delimiter_len(encoded) + encoded;
        if bytes > MAX_POINT_BYTES {
            return Err(AppError::usage(
                "Qdrant document exceeds the request-size limit",
            ));
        }
        let (max_points, target_bytes) = self.limits();
        if !self.points.is_empty()
            && (self.points.len() == max_points || self.bytes + bytes + 1 > target_bytes)
        {
            self.flush(client, collection).await?;
        }
        self.bytes += bytes + 1;
        self.points.push(point);
        // A single large point may exceed the target, but remains below the
        // transport's hard limit. Send it alone rather than accumulating more.
        if self.bytes >= target_bytes || self.points.len() == max_points {
            self.flush(client, collection).await?;
        }
        Ok(())
    }

    #[tracing::instrument(name = "qdrant_staging_flush", skip_all, fields(points = self.points.len(), bytes = self.bytes))]
    pub(in crate::views::qdrant) async fn flush(
        &mut self,
        client: &Client,
        collection: &str,
    ) -> Result<(), AppError> {
        if self.points.is_empty() {
            return Ok(());
        }
        client
            .mutations()?
            .upsert(collection, self.points.clone(), self.wait)
            .await?;
        self.points.clear();
        self.bytes = 0;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod width_bench;
