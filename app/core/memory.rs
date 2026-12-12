//! Reads of saved records through the configured service, masked again with
//! this machine's own output policy.
use super::{Operation, Response, required_shared};
use crate::shared::client::records as client;
use crate::{AppError, config::ResolvedConfig};

pub(super) async fn read(
    operation: Operation,
    configuration: &ResolvedConfig,
) -> Result<Response, AppError> {
    let shared = required_shared(configuration)?;
    let output = configuration.redaction.output();
    match operation {
        Operation::RecordCapture(request) => {
            client::capture(shared, &configuration.records, &request)
                .await
                .map(Response::RecordCapture)
        }
        Operation::ExtractionCheckpoint(request) => client::extraction(shared, &request)
            .await
            .map(Response::ExtractionCheckpoint),
        Operation::RecordMatches(request) => client::matches(shared, &request)
            .await
            .map(Response::RecordMatches),
        Operation::RecallRecords(request) => {
            if let Ok(directory) = std::env::current_dir() {
                super::projects::observe_scope(shared, &request.scope, &directory).await;
            }
            client::recall(shared, &request)
                .await
                .map(Response::RecallRecords)
        }
        Operation::RecordQueue(request) => {
            let mut queue = client::queue(shared, &request).await?;
            let entries = queue.items.iter_mut().flat_map(|item| &mut item.records);
            for entry in entries {
                entry.record.redact(output);
            }
            Ok(Response::RecordQueue(queue))
        }
        Operation::Records(request) => {
            let mut page = crate::shared::list_records(shared, &request).await?;
            for record in &mut page.records {
                record.redact(output);
            }
            Ok(Response::Records(page))
        }
        Operation::Record(request) => {
            let mut record = crate::shared::get_record(shared, &request).await?;
            record.redact(output);
            Ok(Response::Record(record))
        }
        _ => Err(AppError::internal("invalid record read")),
    }
}
