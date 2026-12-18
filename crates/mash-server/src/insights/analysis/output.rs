//! Prepare historically ignores `max_response_bytes`; transport stays hard bounded.
use super::{
    super::dispatch::{self, Code},
    topics::Work,
};
use mash_protocol::{
    insights::analysis_result::Result, shared::client::analytics::RUNTIME_RESPONSE_BYTES,
};
use serde::Serialize;
use std::io::{self, Write};

pub(super) fn encode(
    result: &Result,
    work: &Work<'_>,
    timeout: Code,
) -> std::result::Result<Vec<u8>, Vec<u8>> {
    #[derive(Serialize)]
    struct Success<'a> {
        ok: bool,
        result: &'a Result,
    }
    bounded(
        &Success { ok: true, result },
        RUNTIME_RESPONSE_BYTES,
        work,
        timeout,
    )
}

fn bounded(
    value: &impl Serialize,
    maximum: usize,
    work: &Work<'_>,
    timeout: Code,
) -> std::result::Result<Vec<u8>, Vec<u8>> {
    struct Output<'a, 'b> {
        bytes: Vec<u8>,
        maximum: usize,
        work: &'a Work<'b>,
        interrupted: Option<super::topics::Error>,
        overflow: bool,
    }
    impl Write for Output<'_, '_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if let Err(error) = self.work.check() {
                self.interrupted = Some(error);
                return Err(io::Error::other("analysis interrupted"));
            }
            if bytes.len() > self.maximum.saturating_sub(self.bytes.len()) {
                self.overflow = true;
                return Err(io::Error::other("analysis output exceeds transport budget"));
            }
            if self.bytes.try_reserve(bytes.len()).is_err() {
                self.interrupted = Some(super::topics::Error::Budget);
                return Err(io::Error::other("analysis allocation refused"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut output = Output {
        bytes: Vec::new(),
        maximum,
        work,
        interrupted: None,
        overflow: false,
    };
    serde_json::to_writer(&mut output, value).map_err(|_| {
        if let Some(error) = output.interrupted { super::work_failure(error, timeout) }
        else if output.overflow { dispatch::failure(Code::ResultTooLarge,
            "Prepared analysis exceeds the response transport budget. Narrow or sample the selection.") }
        else { dispatch::failure(Code::WorkerFailed, "Prepared analysis could not be encoded.") }
    })?;
    Ok(output.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::atomic::AtomicBool,
        time::{Duration, Instant},
    };
    #[test]
    fn insights_prepare_full_envelope_budget_counts_metadata_without_trimming() {
        let signal = AtomicBool::new(false);
        let work = Work {
            deadline: Instant::now() + Duration::from_secs(2),
            cancelled: &signal,
            max_bytes: 4096,
        };
        let value = serde_json::json!({"ok":true,"result":{"units":[{"content":"kept whole"}],"sources":["metadata"]}});
        let exact = serde_json::to_vec(&value).unwrap();
        assert_eq!(
            bounded(&value, exact.len(), &work, Code::AnalysisTimeout).unwrap(),
            exact
        );
        let error = bounded(&value, exact.len() - 1, &work, Code::AnalysisTimeout).unwrap_err();
        let error: serde_json::Value = serde_json::from_slice(&error).unwrap();
        assert_eq!(error["error"]["code"], "result_too_large");
    }

    #[test]
    fn insights_prepare_output_interruption_preserves_cancel_and_both_deadline_kinds() {
        for (cancelled, timeout, expected) in [
            (true, Code::AnalysisTimeout, "cancelled"),
            (false, Code::AnalysisTimeout, "analysis_timeout"),
            (false, Code::Deadline, "deadline"),
        ] {
            let signal = AtomicBool::new(cancelled);
            let work = Work {
                deadline: Instant::now(),
                cancelled: &signal,
                max_bytes: 4096,
            };
            let error =
                bounded(&serde_json::json!({"value":"text"}), 4096, &work, timeout).unwrap_err();
            let error: serde_json::Value = serde_json::from_slice(&error).unwrap();
            assert_eq!(error["error"]["code"], expected);
        }
    }
}
