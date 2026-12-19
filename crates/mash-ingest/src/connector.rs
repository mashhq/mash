//! The local process protocol for discovering and reading history sources.
//! The authenticated Mash service uses a separate upload protocol.

use crate::{NormalizedMessage, enrichment, ingestion, subagent::Subagent};
use mash_model::{chat_start::ChatStart, provenance::ChatOrigin};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};
use std::path::PathBuf;

pub use mash_model::platform::connector::PROTOCOL_VERSION as VERSION;
pub const MAX_PARALLEL_READS: usize = 16;

// Some history formats include single large tool results. The length is
// checked before allocating, even when the pipe is controlled by a connector.
const MAX_FRAME: usize = 32 * 1024 * 1024;

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Hello {
        version: u16,
    },
    Configure {
        roots: Vec<PathBuf>,
        #[serde(default)]
        authoritative: bool,
    },
    ConfigureInbox {
        roots: Vec<PathBuf>,
        authoritative: bool,
        retired_exporters: std::collections::BTreeSet<String>,
    },
    SetParseCache {
        directory: PathBuf,
    },
    Scan {
        request_id: u64,
        #[serde(default)]
        sessions: Option<std::collections::BTreeSet<String>>,
    },
    Read {
        request_id: u64,
        source: Source,
    },
    ReadBatch {
        reads: Vec<PendingRead>,
    },
    ReadCurrent {
        reads: Vec<PendingRead>,
    },
    Watch {
        enabled: bool,
    },
    WatchPush {},
    WaitForChange {},
    Stop {},
}

/// One reply stream within a batch. Streams are returned in request order.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PendingRead {
    pub request_id: u64,
    pub source: Source,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// Opaque identifier stable for the connector and its installation scope.
    pub key: String,
    /// Opaque revision from the connector's observation of this source.
    pub revision: String,
    /// Source bytes and activity time are scheduling hints, not identity.
    pub size_bytes: Option<i64>,
    pub activity_ns: Option<i64>,
}

/// A connector supplies observations. The host owns the canonical identity
/// mapping, corroborates optional provenance and applies the import policy.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Chat {
    pub id: String,
    pub title: Option<String>,
    pub project: Option<String>,
    pub repository: Option<String>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub subagent: Option<Subagent>,
    pub origin: Option<ChatOrigin>,
    pub source_session: Option<String>,
    pub main_project: Option<String>,
    pub enrichment: Option<enrichment::Evidence>,
    #[serde(default)]
    pub lineage: crate::claude::Lineage,
    #[serde(default)]
    pub ssh_copy: bool,
    #[serde(default)]
    pub started: ChatStart,
}

impl From<ingestion::Chat> for Chat {
    fn from(chat: ingestion::Chat) -> Self {
        Self {
            id: chat.id,
            title: chat.title,
            project: chat.project,
            repository: chat.repository,
            created_at: chat.created_at,
            updated_at: chat.updated_at,
            subagent: chat.subagent,
            origin: chat.delivery,
            source_session: chat.source_session,
            main_project: chat.main_project,
            enrichment: Some(chat.enrichment),
            lineage: crate::claude::Lineage::new(),
            ssh_copy: chat.ssh_copy,
            started: chat.started,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    Hello {
        version: u16,
        watch: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        read_batch: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        parse_cache: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        watch_push: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        read_current: bool,
    },
    Configured {},
    ParseCacheConfigured {
        enabled: bool,
    },
    Source {
        request_id: u64,
        source: Source,
    },
    InboxSource {
        request_id: u64,
        source: Source,
        file: InboxFile,
    },
    ScanFinished {
        request_id: u64,
        complete: bool,
    },
    Chat {
        request_id: u64,
        chat: Box<Chat>,
    },
    Messages {
        request_id: u64,
        rows: Vec<NormalizedMessage>,
    },
    InboxReadProblem {
        request_id: u64,
        reason: String,
    },
    ReadFinished {
        request_id: u64,
        source: Source,
        outcome: ReadOutcome,
        #[serde(default)]
        malformed_records: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        first_record_issue: Option<crate::diagnostics::RecordIssue>,
    },
    Watching {},
    Change {
        changed: bool,
    },
    Changed {},
    WatchStopped {},
    Failed {
        request_id: Option<u64>,
        reason: Failure,
    },
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InboxFile {
    pub exporter: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadOutcome {
    Complete,
    Empty,
    Incomplete,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    IncompatibleProtocol,
    InvalidConfiguration,
    SourceChanged,
    ReadFailed,
}

/// A framed reader distinguishes clean connection shutdown from an interrupted
/// frame. Callers must still require the appropriate final event for each read.
pub fn receive<T: DeserializeOwned>(input: &mut impl Read) -> io::Result<Option<T>> {
    let mut prefix = [0; 4];
    if input.read(&mut prefix[..1])? == 0 {
        return Ok(None);
    }
    input.read_exact(&mut prefix[1..])?;
    let mut bytes = vec![0; payload_length(prefix)?];
    input.read_exact(&mut bytes)?;
    decode_payload(&bytes).map(Some)
}

/// Serializes a whole bounded event before writing any part of it onto the
/// pipe. Buffer ownership stays with the sender so a stream can reuse storage.
pub fn send<T: Serialize>(
    output: &mut impl Write,
    buffer: &mut Vec<u8>,
    value: &T,
) -> io::Result<()> {
    let header = encode_payload(buffer, value)?;
    output.write_all(&header)?;
    output.write_all(buffer)
}

pub fn payload_length(prefix: [u8; 4]) -> io::Result<usize> {
    let length = u32::from_le_bytes(prefix) as usize;
    if !(1..=MAX_FRAME).contains(&length) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid connector frame length",
        ));
    }
    Ok(length)
}

pub fn decode_payload<T: DeserializeOwned>(bytes: &[u8]) -> io::Result<T> {
    serde_json::from_slice(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid connector frame"))
}

pub fn encode_payload<T: Serialize>(buffer: &mut Vec<u8>, value: &T) -> io::Result<[u8; 4]> {
    buffer.clear();
    serde_json::to_writer(FrameBuffer(buffer), value)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid connector event"))?;
    let length = u32::try_from(buffer.len()).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidData, "invalid connector frame length")
    })?;
    Ok(length.to_le_bytes())
}

struct FrameBuffer<'a>(&'a mut Vec<u8>);

impl Write for FrameBuffer<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > MAX_FRAME - self.0.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "connector event exceeds frame limit",
            ));
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_frames_keep_their_types_and_request_identity() {
        let mut wire = Vec::new();
        let mut buffer = Vec::new();
        send(&mut wire, &mut buffer, &Request::Hello { version: VERSION }).unwrap();
        send(
            &mut wire,
            &mut buffer,
            &Request::Scan {
                request_id: 14,
                sessions: None,
            },
        )
        .unwrap();
        let mut input = wire.as_slice();
        assert!(matches!(
            receive(&mut input).unwrap(),
            Some(Request::Hello { version: VERSION })
        ));
        assert!(matches!(
            receive(&mut input).unwrap(),
            Some(Request::Scan {
                request_id: 14,
                sessions: None
            })
        ));
        assert!(receive::<Request>(&mut input).unwrap().is_none());
    }

    #[test]
    fn truncated_and_oversized_frames_are_not_end_of_stream() {
        for bytes in [&[1, 0][..], &[5, 0, 0, 0, b'{'][..]] {
            let error = receive::<Request>(&mut &*bytes).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        }
        let oversized = (u32::try_from(MAX_FRAME).unwrap() + 1).to_le_bytes();
        for bytes in [[0; 4], oversized] {
            let error = receive::<Request>(&mut bytes.as_slice()).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        }
    }

    #[test]
    fn an_unknown_wire_field_cannot_enter_the_connector_host() {
        let bytes = br#"{"type":"stop","reason":"<untrusted>"}"#;
        let mut frame = u32::try_from(bytes.len()).unwrap().to_le_bytes().to_vec();
        frame.extend(bytes);
        let error = receive::<Request>(&mut frame.as_slice()).unwrap_err();
        assert_eq!(error.to_string(), "invalid connector frame");
    }
}
