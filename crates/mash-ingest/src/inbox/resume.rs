//! Resume committed inbox prefixes using the shared source proof and durable log ordering.
use super::{
    Export,
    format::{Header, MAX_BYTES},
    read, source,
};
use crate::{
    AppError, NormalizedMessage, ParsedFile, SourceStamp, prefix,
    resume::{Kept, Read},
};
use mash_model::platform::durable;
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, Read as _},
    path::Path,
};

const MAX_LOG_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    reader: String,
    whole_at: i64,
    header: Header,
    offset: u64,
    digest: String,
    log_bytes: u64,
    messages: usize,
}

fn reader(build: &str) -> String {
    format!(
        "inbox:{}:{}:{}",
        super::format::VERSION,
        crate::certificate::interpretation_version(crate::provider::Provider::Custom),
        build
    )
}

fn load(kept: &Kept, exporter: &str, reader: &str) -> Option<(Manifest, Export)> {
    let bytes = durable::read(&kept.manifest, 64 * 1024).ok()?;
    let manifest: Manifest = serde_json::from_slice(&bytes).ok()?;
    if manifest.reader != reader
        || jiff::Timestamp::now()
            .as_second()
            .saturating_sub(manifest.whole_at)
            >= 86400
    {
        return None;
    }
    manifest.header.validate(exporter).ok()?;
    if manifest.messages > super::format::MAX_MESSAGES || manifest.offset > MAX_BYTES {
        return None;
    }
    let file = durable::prefix(&kept.log, manifest.log_bytes, MAX_LOG_BYTES).ok()?;
    let mut messages = Vec::new();
    let mut reader = std::io::BufReader::new(file);
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line).ok()? != 0 {
        if line.last() != Some(&b'\n') {
            return None;
        }
        messages.push(serde_json::from_slice::<NormalizedMessage>(&line).ok()?);
        line.clear();
        if messages.len() > manifest.messages {
            return None;
        }
    }
    if messages.len() != manifest.messages {
        return None;
    }
    let export = Export {
        header: manifest.header.clone(),
        messages,
        committed_bytes: manifest.offset,
    };
    Some((manifest, export))
}

pub(crate) fn parse(
    path: &Path,
    stamp: &mut SourceStamp,
    kept: &Kept,
    build: &str,
) -> Result<(ParsedFile, Read), AppError> {
    let exporter = source::exporter(path)?;
    if u64::try_from(stamp.size_bytes).is_ok_and(|bytes| bytes > MAX_BYTES) {
        return Err(AppError::usage("inbox file exceeds 256 MiB"));
    }
    let reader = reader(build);
    let loaded = load(kept, exporter, &reader);
    let previous = loaded
        .as_ref()
        .map(|(manifest, _)| (manifest.offset, manifest.digest.as_str()));
    let mut capture = prefix::capture_from(path, stamp, previous)?;
    stamp.prefix = Some(capture.proof.clone());
    let loaded = loaded.filter(|_| capture.resumed);
    let (manifest, previous) = loaded.map_or((None, None), |(manifest, export)| {
        (Some(manifest), Some(export))
    });
    let start = manifest.as_ref().map_or(0, |manifest| manifest.offset);
    let baseline = manifest.as_ref().map_or(0, |manifest| manifest.messages);
    let mut bytes = Vec::new();
    capture
        .complete
        .read_to_end(&mut bytes)
        .map_err(AppError::io)?;
    let export = read::extend(&bytes, exporter, previous)?;
    let length = usize::try_from(export.committed_bytes - start)
        .map_err(|_| AppError::internal("inbox committed offset is out of range"))?;
    let complete = bytes
        .get(..length)
        .ok_or_else(|| AppError::internal("inbox committed offset exceeds capture"))?;
    capture.retained_hash.update(complete);
    let digest = capture.retained_hash.finalize().to_hex().to_string();
    let mut entries = Vec::new();
    for message in &export.messages[baseline..] {
        serde_json::to_writer(&mut entries, message)
            .map_err(|_| AppError::internal("could not encode an inbox cache"))?;
        entries.push(b'\n');
    }
    let log_bytes = if let Some(manifest) = &manifest {
        durable::append(&kept.log, manifest.log_bytes, &entries).map_err(AppError::io)?;
        manifest.log_bytes + entries.len() as u64
    } else {
        durable::remove_file(&kept.manifest).map_err(AppError::io)?;
        durable::replace(&kept.log, &entries).map_err(AppError::io)?;
        entries.len() as u64
    };
    let next = Manifest {
        reader,
        whole_at: manifest.as_ref().map_or_else(
            || jiff::Timestamp::now().as_second(),
            |manifest| manifest.whole_at,
        ),
        header: export.header.clone(),
        offset: export.committed_bytes,
        digest,
        log_bytes,
        messages: export.messages.len(),
    };
    let metadata = serde_json::to_vec(&next)
        .map_err(|_| AppError::internal("could not encode an inbox cache manifest"))?;
    durable::replace(&kept.manifest, &metadata).map_err(AppError::io)?;
    let reading = Read {
        resumed: manifest.is_some(),
        kept_bytes: entries.len() as u64 + metadata.len() as u64,
    };
    Ok((source::normalized(path, exporter, export)?, reading))
}
