//! Validate discovery events from a connector process.
use super::{Discovery, MAX_SOURCES, Process, ScanError, failed, protocol_error, validate_source};
use mash_ingest::connector::{Event, Request};
use std::collections::BTreeSet;

impl Process {
    #[tracing::instrument(name = "connector_scan", skip_all)]
    pub(crate) async fn scan(
        &mut self,
        sessions: Option<BTreeSet<String>>,
    ) -> Result<Discovery, ScanError> {
        let request_id = self.next_request().map_err(ScanError::Connector)?;
        self.send(&Request::Scan {
            request_id,
            sessions,
        })
        .await
        .map_err(ScanError::Connector)?;
        let mut keys = BTreeSet::new();
        let mut sources = Vec::new();
        loop {
            let source = match self.receive().await.map_err(ScanError::Connector)? {
                Event::Source {
                    request_id: id,
                    source,
                } if id == request_id => source,
                Event::ScanFinished {
                    request_id: id,
                    complete,
                } if id == request_id => {
                    return Ok(Discovery { sources, complete });
                }
                Event::Failed {
                    request_id: Some(id),
                    reason,
                } if id == request_id => return Err(ScanError::Discovery(failed(reason))),
                _ => return Err(ScanError::Connector(protocol_error())),
            };
            validate_source(&source).map_err(ScanError::Connector)?;
            if sources.len() == MAX_SOURCES || !keys.insert(source.key.clone()) {
                return Err(ScanError::Connector(protocol_error()));
            }
            sources.push(source);
        }
    }
}
