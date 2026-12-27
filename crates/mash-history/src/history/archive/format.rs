use super::{invalid, io_error, protocol};
use crate::{
    AppError,
    provider::Provider,
    shared::protocol::{ChatRecord, MessageRecord},
};
use mash_ingest::{
    NormalizedMessage,
    certificate::Certificate,
    ingestion::{Chat, Source, Stamp},
};
use mash_storage::records::transfer;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, BufWriter};

const MAX_LINE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Header {
    pub format_version: u32,
    pub source_instance: String,
    pub revision: i64,
    pub record_owner: String,
    pub record_revision: i64,
    pub coverage: Option<Certificate>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Frame {
    Header(Header),
    Attachment {
        digest: String,
        data: String,
    },
    Chat {
        chat: ChatRecord,
        ssh_copy: bool,
        source_session: Option<String>,
        /// The main checkout indexing recorded for the chat's folder.
        /// Format 2.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        main_project: Option<String>,
    },
    Message {
        message: MessageRecord,
    },
    Tombstone {
        provider: Provider,
        chat_id: String,
        forgotten_at: i64,
    },
    Source {
        source: Source,
        metadata: Option<Chat>,
        stamp: Stamp,
    },
    SourceMessage {
        source: Source,
        ordinal: i64,
        message: NormalizedMessage,
    },
    Lineage {
        source: Source,
        message_id: String,
        parent_id: Option<String>,
    },
    Scan {
        provider: Provider,
        interpretation_version: u32,
        authoritative: bool,
        cutoff_modified_ns: Option<i64>,
        complete: Option<bool>,
    },
    Rejection {
        source: Source,
        modified_ns: i64,
    },
    Memory {
        row: transfer::Row,
    },
    /// What the person called a project. Format 2.
    Project {
        project: super::projects::Place,
        name: Option<String>,
        colour: Option<crate::projects::Colour>,
        icon: Option<mash_model::topic_icon::TopicIcon>,
        created_at: i64,
        updated_at: i64,
    },
    /// An address or folder that is part of a project. Format 2.
    ProjectAlias {
        identifier: super::projects::Place,
        project: super::projects::Place,
        source: crate::projects::Source,
        created_at: i64,
    },
    End {
        digest: String,
        frames: u64,
        chats: u64,
        messages: u64,
    },
}

#[derive(Default)]
pub(super) struct Counts {
    pub frames: u64,
    pub chats: u64,
    pub messages: u64,
}

impl Counts {
    pub fn observe(&mut self, frame: &Frame) {
        self.frames += 1;
        self.chats += u64::from(matches!(frame, Frame::Chat { .. }));
        self.messages += u64::from(matches!(frame, Frame::Message { .. }));
    }
}

pub(super) struct Writer {
    file: BufWriter<tokio::fs::File>,
    hash: blake3::Hasher,
    bytes: u64,
    counts: Counts,
    version: u32,
}

impl Writer {
    pub fn new(file: tokio::fs::File) -> Self {
        Self {
            file: BufWriter::new(file),
            hash: blake3::Hasher::new(),
            bytes: 0,
            counts: Counts::default(),
            version: 0,
        }
    }

    pub async fn write(&mut self, frame: &Frame) -> Result<(), AppError> {
        if let Frame::Header(header) = frame {
            self.version = header.format_version;
        }
        let mut bytes = serde_json::to_vec(frame).map_err(|_| invalid("row cannot be encoded"))?;
        bytes.push(b'\n');
        if bytes.len() as u64 > MAX_LINE_BYTES {
            return Err(invalid("row exceeds the per-row archive size limit"));
        }
        if self.bytes + bytes.len() as u64 > protocol::MAX_ARCHIVE_BYTES {
            return Err(invalid("archive exceeds the total archive size limit"));
        }
        self.file.write_all(&bytes).await.map_err(io_error)?;
        self.hash.update(&bytes);
        self.bytes += bytes.len() as u64;
        self.counts.observe(frame);
        Ok(())
    }

    pub async fn finish(mut self) -> Result<protocol::Manifest, AppError> {
        self.write(&Frame::End {
            digest: self.hash.finalize().to_hex().to_string(),
            frames: self.counts.frames,
            chats: self.counts.chats,
            messages: self.counts.messages,
        })
        .await?;
        self.file.flush().await.map_err(io_error)?;
        self.file.get_ref().sync_all().await.map_err(io_error)?;
        Ok(protocol::Manifest {
            format_version: self.version,
            digest: self.hash.finalize().to_hex().to_string(),
            bytes: self.bytes,
            chats: self.counts.chats,
            messages: self.counts.messages,
        })
    }
}

pub(super) struct Reader {
    file: BufReader<tokio::fs::File>,
    hash: blake3::Hasher,
    counts: Counts,
    ended: bool,
    bytes: u64,
}

impl Reader {
    pub fn new(file: tokio::fs::File) -> Self {
        Self {
            file: BufReader::new(file),
            hash: blake3::Hasher::new(),
            counts: Counts::default(),
            ended: false,
            bytes: 0,
        }
    }

    pub async fn next(&mut self) -> Result<Frame, AppError> {
        let mut bytes = Vec::new();
        (&mut self.file)
            .take(MAX_LINE_BYTES + 1)
            .read_until(b'\n', &mut bytes)
            .await
            .map_err(io_error)?;
        if self.ended
            || bytes.is_empty()
            || bytes.len() as u64 > MAX_LINE_BYTES
            || bytes.last() != Some(&b'\n')
        {
            return Err(invalid("missing footer or oversized/truncated row"));
        }
        let frame: Frame = serde_json::from_slice(&bytes).map_err(|_| invalid("malformed row"))?;
        self.bytes += bytes.len() as u64;
        if self.bytes > protocol::MAX_ARCHIVE_BYTES {
            return Err(invalid("archive exceeds the total size limit"));
        }
        if let Frame::End {
            digest,
            frames,
            chats,
            messages,
        } = &frame
        {
            if digest != self.hash.finalize().to_hex().as_str()
                || *frames != self.counts.frames
                || *chats != self.counts.chats
                || *messages != self.counts.messages
            {
                return Err(invalid("footer does not match the archive"));
            }
            self.ended = true;
        }
        self.hash.update(&bytes);
        self.counts.observe(&frame);
        Ok(frame)
    }

    pub async fn finish(mut self, digest: &str) -> Result<(), AppError> {
        let mut extra = [0; 1];
        if !self.ended
            || self.file.read(&mut extra).await.map_err(io_error)? != 0
            || digest != self.hash.finalize().to_hex().as_str()
        {
            return Err(invalid("archive digest or end of file does not match"));
        }
        Ok(())
    }
}
