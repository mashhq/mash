//! Four MiB typed document files; reuse chart lock, JSON admission and durable I/O.
use super::{Error, MAX_BYTES, Result, SavedDocument, Work, bounds, shape, store::Store, topics};
use mash_model::platform;
use std::{fs, io};

impl Store {
    pub(super) fn read(&self, id: &str, work: &Work<'_>) -> Result<SavedDocument> {
        work.check()?;
        let path = super::super::files::path(&self.directory, id)?;
        let metadata = fs::symlink_metadata(&path).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                super::super::Error::NotFound
            } else {
                error.into()
            }
        })?;
        if metadata.is_symlink() || metadata.len() > MAX_BYTES as u64 {
            return Err(super::super::Error::InvalidReport(
                "A saved document cannot be a symbolic link or exceed four MiB.",
            )
            .into());
        }
        work.allocation(
            usize::try_from(metadata.len())
                .map_err(|_| topics::Error::Budget)?
                .saturating_mul(2)
                .saturating_add(64 * 1024),
        )?;
        let raw = platform::durable::read(&path, MAX_BYTES)?;
        super::super::files::decode_admission(&raw, work)?;
        let mut saved: SavedDocument = serde_json::from_slice(&raw).map_err(|_| {
            super::super::Error::InvalidReport("The saved report format is unsupported.")
        })?;
        let held = bounds::saved(&saved, work)?.saturating_add(raw.capacity());
        work.allocation(held)?;
        let child = Work {
            max_bytes: work
                .max_bytes
                .checked_sub(held)
                .ok_or(topics::Error::Budget)?,
            ..*work
        };
        let valid = if saved.format_version != 1 || saved.revision == 0 || saved.id != id {
            Err(super::invalid(
                "The saved document version, revision or identity is invalid.",
            ))
        } else {
            shape::canonical(&mut saved.definition, &child)
        };
        valid.map_err(|error| match error {
            Error::Store(super::super::Error::Work(_)) | Error::Period(_) => error,
            _ => {
                super::super::Error::InvalidReport("The saved report format is unsupported.").into()
            }
        })?;
        work.allocation(bounds::saved(&saved, work)?.saturating_add(raw.capacity()))?;
        Ok(saved)
    }
    pub(super) fn write(&self, saved: &SavedDocument, work: &Work<'_>) -> Result<()> {
        #[derive(serde::Serialize)]
        struct DefinitionDisk<'a> {
            name: &'a str,
            scope: super::calendar::Identity<'a>,
            period: &'a mash_protocol::insights::documents::DateRange,
            time_zone: &'a str,
            sections: &'a [mash_protocol::insights::documents::ReportSection],
        }
        #[derive(serde::Serialize)]
        struct Disk<'a> {
            format_version: u32,
            id: &'a str,
            revision: u64,
            created_at: &'a str,
            updated_at: &'a str,
            definition: DefinitionDisk<'a>,
        }
        let value = Disk {
            format_version: saved.format_version,
            id: &saved.id,
            revision: saved.revision,
            created_at: &saved.created_at,
            updated_at: &saved.updated_at,
            definition: DefinitionDisk {
                name: &saved.definition.name,
                scope: (&saved.definition.scope).into(),
                period: &saved.definition.period,
                time_zone: &saved.definition.time_zone,
                sections: &saved.definition.sections,
            },
        };
        let raw =
            super::super::files::encode(&value, bounds::saved(saved, work)?, MAX_BYTES, work)?;
        work.check()?;
        platform::durable::replace(
            &super::super::files::path(&self.directory, &saved.id)?,
            &raw,
        )?;
        Ok(())
    }
}
