//! Normalize only actual released request defaults; retain execution dates.
use super::{
    super::{
        chart_metadata::{controls::Controls, objects::Fields},
        dates,
        dispatch::{self, Code},
    },
    records,
};
use mash_model::provider::Provider;
use mash_protocol::insights::analysis::{self, Options};
use serde::Deserialize;
use serde_json::value::RawValue;

pub(in crate::insights) fn decode(raw: &RawValue) -> Result<Options, Vec<u8>> {
    let Fields(mut fields) =
        serde_json::from_str(raw.get()).map_err(|_| dispatch::invalid_request())?;
    for field in ["limits", "embeddings", "timeline"] {
        if let Some(raw) = fields.get(field)
            && (field != "timeline" || raw.get() != "null")
        {
            records::object(raw).map_err(|_| dispatch::invalid_request())?;
        }
    }
    if let Some(raw) = fields.get("selection") {
        records::scope_records(raw).map_err(|_| dispatch::invalid_request())?;
        let Fields(selection) =
            serde_json::from_str(raw.get()).map_err(|_| dispatch::invalid_request())?;
        if let Some(agents) = selection.get("agents")
            && agents.get() != "null"
        {
            let values: Vec<&RawValue> =
                serde_json::from_str(agents.get()).map_err(|_| dispatch::invalid_request())?;
            for value in values {
                // Invalid types are malformed requests. An unknown string
                // cannot name a canonical execution provider.
                let _: String =
                    serde_json::from_str(value.get()).map_err(|_| dispatch::invalid_request())?;
                if serde_json::from_str::<Provider>(value.get()).is_err() {
                    return Err(dispatch::failure(
                        Code::UnknownSelection,
                        "An analytical agent selection is unavailable.",
                    ));
                }
            }
        }
    }
    let encoded_controls = fields
        .get("controls")
        .map(|raw| {
            records::object(raw).map_err(|_| dispatch::invalid_request())?;
            let controls: Controls =
                serde_json::from_str(raw.get()).map_err(|_| dispatch::invalid_request())?;
            serde_json::value::to_raw_value(&controls.0).map_err(|_| dispatch::invalid_request())
        })
        .transpose()?;
    if let Some(controls) = &encoded_controls {
        fields.insert("controls".to_owned(), controls);
    }
    let options = Options::deserialize(
        serde::de::value::MapDeserializer::<_, serde_json::Error>::new(fields.into_iter()),
    )
    .map_err(|_| dispatch::invalid_request())?;
    // Private legacy dates accept CPython's aware grammar/range. Validate
    // their real instants, then reuse shared non-date checks on a small copy.
    // The original Options remain intact for preparation and fingerprints.
    let start = instant(options.selection.start.as_deref())?;
    let end = instant(options.selection.end.as_deref())?;
    if start.zip(end).is_some_and(|(start, end)| start >= end) {
        return Err(dispatch::invalid_request());
    }
    let mut checked = options.clone();
    checked.selection.start = None;
    checked.selection.end = None;
    analysis::validation::validate(&checked).map_err(|_| dispatch::invalid_request())?;
    Ok(options)
}

fn instant(value: Option<&str>) -> Result<Option<i64>, Vec<u8>> {
    value
        .map(|value| {
            let aware = dates::parse(value).ok_or_else(dispatch::invalid_request)?;
            Ok(aware.instant())
        })
        .transpose()
}
