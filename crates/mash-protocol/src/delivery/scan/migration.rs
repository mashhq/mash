//! A retired inbox cannot resume publishing because a connector was disabled.
use crate::{AppError, config::LegacyInbox};
use mash_model::{platform::durable, provider::valid_exporter};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    io::ErrorKind,
    path::Path,
};

const MAX_BYTES: usize = 1024 * 1024;

pub(super) fn retire_inboxes(
    directory: &Path,
    migrated: BTreeMap<String, LegacyInbox>,
) -> Result<BTreeMap<String, LegacyInbox>, AppError> {
    let path = directory.join("inbox-migrations.json");
    let mut retired = load_retired_inboxes(directory)?;
    let previous = retired.len();
    for (id, inbox) in migrated {
        match retired.entry(id) {
            Entry::Vacant(slot) => {
                slot.insert(inbox);
            }
            Entry::Occupied(slot) if slot.get() != &inbox => {
                return Err(AppError::configuration(format!(
                    "connector {} must keep its recorded legacy inbox source identities",
                    slot.key()
                )));
            }
            Entry::Occupied(_) => {}
        }
    }
    if retired.len() != previous {
        let bytes = serde_json::to_vec(&retired)
            .map_err(|_| AppError::internal("could not encode retired inbox exporters"))?;
        if bytes.len() > MAX_BYTES {
            return Err(AppError::configuration("too many retired inbox exporters"));
        }
        durable::replace(&path, &bytes).map_err(AppError::io)?;
    }
    Ok(retired)
}

pub(super) fn load_retired_inboxes(
    directory: &Path,
) -> Result<BTreeMap<String, LegacyInbox>, AppError> {
    let retired: BTreeMap<String, LegacyInbox> =
        match durable::read(&directory.join("inbox-migrations.json"), MAX_BYTES) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| AppError::configuration("could not read retired inbox exporters"))?,
            Err(error) if error.kind() == ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => return Err(AppError::io(error)),
        };
    if retired
        .iter()
        .any(|(id, inbox)| !valid_exporter(id) || !inbox.root.is_absolute())
    {
        return Err(AppError::configuration("invalid retired inbox exporter"));
    }
    Ok(retired)
}
