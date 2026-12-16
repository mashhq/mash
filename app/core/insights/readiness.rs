//! How the readiness check of an installed Insights runtime
//! (`mash_stack::native::insights`) reads the runtime's answers: with the
//! types Mash reads every answer with, so a runtime that answers in a shape
//! Mash cannot read is not installed.
use super::analysis::{self, Action};
use mash_stack::InsightsAnswers;

/// The application's reading of the check's answers.
pub const ANSWERS: InsightsAnswers = InsightsAnswers { request, answers };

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
    let answered = match &result {
        analysis::Result::Preview {
            source_revision, ..
        } => action == Action::Preview && source_revision == revision,
        analysis::Result::Topics { provenance, .. } => {
            action == Action::Topics && provenance.source_revision == revision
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
        include_str!("../../../crates/mash-stack/src/native/insights/readiness/check.json");
    const PREVIEW: &str =
        include_str!("../../../crates/mash-stack/src/native/insights/readiness/preview.json");
    const TOPICS: &str =
        include_str!("../../../crates/mash-stack/src/native/insights/readiness/topics.json");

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
        assert_eq!(names, ["a preview", "a theme fit"]);
        for ((_, options), answer) in requests.iter().zip([PREVIEW, TOPICS]) {
            (ANSWERS.answers)(options, result(answer), "readiness-check").unwrap();
        }
    }

    #[test]
    fn an_answer_mash_cannot_read_or_to_another_request_fails() {
        let requests = requests();
        let topics = &requests[1].1;
        // A field Mash's types require is missing from the theme fit.
        let mut missing = result(TOPICS);
        missing.as_object_mut().unwrap().remove("provenance");
        assert_eq!(
            (ANSWERS.answers)(topics, missing, "readiness-check").unwrap_err(),
            "Mash cannot read its answer (missing field `provenance`)"
        );
        // It answers another request than the one asked.
        assert_eq!(
            (ANSWERS.answers)(topics, result(PREVIEW), "readiness-check").unwrap_err(),
            "it answered a different request"
        );
    }
}
