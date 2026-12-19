//! Validate discovery events and retain local compatibility report metadata.
use super::{
    Discovery, MAX_SOURCES, Mode, Process, ScanError, failed, protocol_error, validate_source,
};
use mash_ingest::connector::{Event, Request};
use std::collections::{BTreeMap, BTreeSet};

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
        let mut inbox_files = BTreeMap::new();
        let limit = match self.mode {
            Mode::Reader => MAX_SOURCES,
            Mode::Inbox => {
                mash_ingest::inbox::format::MAX_EXPORTERS * mash_ingest::inbox::format::MAX_CHATS
            }
        };
        loop {
            let (source, file) = match self.receive().await.map_err(ScanError::Connector)? {
                Event::Source {
                    request_id: id,
                    source,
                } if id == request_id && self.mode == Mode::Reader => (source, None),
                Event::InboxSource {
                    request_id: id,
                    source,
                    file,
                } if id == request_id
                    && self.mode == Mode::Inbox
                    && mash_model::provider::valid_exporter(&file.exporter)
                    && !file.name.is_empty()
                    && file.name.chars().count() <= 256 =>
                {
                    (source, Some(file))
                }
                Event::ScanFinished {
                    request_id: id,
                    complete,
                } if id == request_id => {
                    return Ok(Discovery {
                        sources,
                        complete,
                        inbox_files,
                    });
                }
                Event::Failed {
                    request_id: Some(id),
                    reason,
                } if id == request_id => return Err(ScanError::Discovery(failed(reason))),
                _ => return Err(ScanError::Connector(protocol_error())),
            };
            validate_source(&source).map_err(ScanError::Connector)?;
            if sources.len() == limit || !keys.insert(source.key.clone()) {
                return Err(ScanError::Connector(protocol_error()));
            }
            if let Some(file) = file {
                inbox_files.insert(source.key.clone(), file);
            }
            sources.push(source);
        }
    }
}
