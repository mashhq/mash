use super::{Queue, job, store};
use crate::AppError;
use mash_ingest::ingestion::{MAX_UPLOAD_BATCH, MAX_UPLOAD_BATCH_BYTES, UploadBatch};

impl Queue {
    /// Deltas can require retransmission before the next source is published.
    /// Keep a delta job separate from other jobs, even on queue recovery.
    #[tracing::instrument(name = "delivery_read_batch", skip_all)]
    pub(crate) fn batch(&self) -> Result<UploadBatch, AppError> {
        self.require_sealed()?;
        let mut uploads = Vec::new();
        let mut statement = self
            .connection
            .prepare(
                "SELECT sequence, length(upload), upload FROM commands ORDER BY sequence LIMIT ?1",
            )
            .map_err(AppError::database)?;
        let mut rows = statement
            .query([MAX_UPLOAD_BATCH as i64])
            .map_err(AppError::database)?;
        let mut current_job = None::<super::Job>;
        let mut bytes = 32; // Envelope and separators.
        while let Some(row) = rows.next().map_err(AppError::database)? {
            let first: i64 = row.get(0).map_err(AppError::database)?;
            let size = usize::try_from(row.get::<_, i64>(1).map_err(AppError::database)?)
                .map_err(|_| store::invalid())?;
            let sequence = store::unsigned(first)?;
            if current_job.as_ref().is_none_or(|job| sequence > job.last) {
                let next = job(&self.connection, sequence)?;
                if current_job
                    .as_ref()
                    .is_some_and(|job| job.delta || next.delta)
                {
                    break;
                }
                current_job = Some(next);
            }
            if bytes + size > MAX_UPLOAD_BATCH_BYTES {
                break;
            }
            let encoded: Vec<u8> = row.get(2).map_err(AppError::database)?;
            let expected = self
                .delivery
                .acknowledged
                .checked_add(uploads.len() as u64 + 1)
                .ok_or_else(|| AppError::usage("upload sequence exhausted"))?;
            uploads.push(self.decode_upload(first, &encoded, expected)?);
            bytes += size + 1;
        }
        Ok(UploadBatch { uploads })
    }

    pub(crate) fn pending_batch_full(&self) -> Result<bool, AppError> {
        let (bytes, commands): (i64, i64) = self
            .connection
            .query_row(
                "SELECT coalesce(sum(bytes), 0), coalesce(sum(last - first + 1), 0) FROM jobs",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(AppError::database)?;
        Ok(store::unsigned(bytes)? >= MAX_UPLOAD_BATCH_BYTES as u64 / 2
            || store::unsigned(commands)? >= (MAX_UPLOAD_BATCH - 2) as u64)
    }
}
