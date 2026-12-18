//! How the readiness check of an installed Insights runtime
//! (`mash_host::native::insights`) reads the runtime's answers: with the
//! types Mash reads every answer with, so a runtime that answers in a shape
//! Mash cannot read is not installed.
use super::analysis::{self, Action};
use mash_host::InsightsAnswers;

/// The application's reading of the check's answers.
pub const ANSWERS: InsightsAnswers = InsightsAnswers { request, answers };

const FINGERPRINTS: [&str; 6] = [
    "99a41338c682697f1e8d6cdfbe5fa899958b0d6c2db88ca6f88a3977acc09cd6",
    "9e247f99a3c813f5b457bf1d71c9d9d2babc2ad9dd1cef5c19a538433a39a22a",
    "0a72591e3d3c53bfb186dffc8fa178c8edba84aa1d503c82a723b9027e6177f2",
    "a3c6decc1a520d12fd5065210ac83c228a2c94dd9f48f864bac0d1235f32c75c",
    "6ddd242e36b797735469468594a495acce4ff65c92221f77d0946736d5f31e83",
    "af553eeb490c8eed06e1220e75981c2274f9c101322e786ee70ae0fdda995247",
];

fn request(written: &serde_json::Value) -> Result<(&'static str, serde_json::Value), String> {
    let options: analysis::Options =
        serde_json::from_value(written.clone()).map_err(|error| error.to_string())?;
    let what = match options.action {
        Action::Preview => "a preview",
        Action::Prepare => "a preparation",
        Action::Topics => "a theme fit",
        Action::Clusters => "a clustering",
        Action::Reflection => "a reflection",
    };
    let options = serde_json::to_value(&options).map_err(|error| error.to_string())?;
    Ok((what, options))
}

fn answers(
    options: &serde_json::Value,
    result: serde_json::Value,
    revision: &str,
) -> Result<(), String> {
    let action = serde_json::from_value::<analysis::Options>(options.clone())
        .map_err(|error| error.to_string())?
        .action;
    let result: analysis::Result = serde_json::from_value(result)
        .map_err(|error| format!("Mash cannot read its answer ({error})"))?;
    let answered =
        match &result {
            analysis::Result::Preview {
                source_revision, ..
            } => action == Action::Preview && source_revision == revision,
            analysis::Result::Prepare {
                source_revision,
                units,
                guidance,
                coverage,
                ..
            } => {
                action == Action::Prepare
                    && source_revision == revision
                    && units.len() == 6
                    && guidance.is_empty()
                    && coverage.selected_units == 6
                    && coverage.analysed_units == 0
                    && units.iter().zip(FINGERPRINTS).enumerate().all(
                        |(index, (unit, fingerprint))| {
                            unit.reference.source_id == "check"
                                && unit.reference.chat_id == format!("chat-{index}")
                                && unit.fingerprint == fingerprint
                        },
                    )
            }
            _ => false,
        };
    if answered {
        Ok(())
    } else {
        Err("it answered a different request".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::ANSWERS;

    const CHECK: &str =
        include_str!("../../../crates/mash-host/src/native/insights/readiness/check.json");
    const PREVIEW: &str =
        include_str!("../../../crates/mash-host/src/native/insights/readiness/preview.json");
    const PREPARE: &str =
        include_str!("../../../crates/mash-host/src/native/insights/readiness/prepare.json");

    /// The check's requests as Mash sends them, and the real runtime's
    /// answers to them, each as the check reads it.
    fn requests() -> Vec<(&'static str, serde_json::Value)> {
        let check: serde_json::Value = serde_json::from_str(CHECK).unwrap();
        check["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|written| (ANSWERS.request)(written).unwrap())
            .collect()
    }

    fn result(answer: &str) -> serde_json::Value {
        serde_json::from_str::<serde_json::Value>(answer).unwrap()["result"].clone()
    }

    #[test]
    fn the_real_runtime_answers_the_check_in_a_shape_mash_reads() {
        let requests = requests();
        let names: Vec<_> = requests.iter().map(|(what, _)| *what).collect();
        assert_eq!(names, ["a preview", "a preparation"]);
        for ((_, options), answer) in requests.iter().zip([PREVIEW, PREPARE]) {
            (ANSWERS.answers)(options, result(answer), "readiness-check").unwrap();
        }
    }

    #[test]
    fn an_answer_mash_cannot_read_or_to_another_request_fails() {
        let requests = requests();
        let topics = &requests[1].1;
        // A field Mash's types require is missing from the theme fit.
        let mut missing = result(PREPARE);
        missing.as_object_mut().unwrap().remove("units");
        assert_eq!(
            (ANSWERS.answers)(topics, missing, "readiness-check").unwrap_err(),
            "Mash cannot read its answer (missing field `units`)"
        );
        // It answers another request than the one asked.
        assert_eq!(
            (ANSWERS.answers)(topics, result(PREVIEW), "readiness-check").unwrap_err(),
            "it answered a different request"
        );
        let mut changed = result(PREPARE);
        changed["units"][0]["fingerprint"] = serde_json::json!("0".repeat(64));
        assert_eq!(
            (ANSWERS.answers)(topics, changed, "readiness-check").unwrap_err(),
            "it answered a different request"
        );
    }
}
