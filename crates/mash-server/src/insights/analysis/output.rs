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

pub(in crate::insights) fn encode(
    result: &Result,
    work: &Work<'_>,
    timeout: Code,
) -> std::result::Result<Vec<u8>, Vec<u8>> {
    #[derive(Serialize)]
    struct Success<'a> {
        ok: bool,
        result: &'a Result,
    }
    let maximum = match result {
        Result::Topics { provenance, .. } => {
            (provenance.request.limits.max_response_bytes as usize).min(RUNTIME_RESPONSE_BYTES)
        }
        _ => RUNTIME_RESPONSE_BYTES,
    };
    bounded(&Success { ok: true, result }, maximum, work, timeout)
}

pub(in crate::insights) fn bounded(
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
            if bytes.len()
                > self
                    .maximum
                    .min(self.work.max_bytes)
                    .saturating_sub(self.bytes.len())
            {
                self.overflow = true;
                return Err(io::Error::other("analysis output exceeds transport budget"));
            }
            let required = self.bytes.len().saturating_add(bytes.len());
            if required > self.bytes.capacity() {
                let capacity = required
                    .max(self.bytes.capacity().saturating_mul(2).max(4096))
                    .min(self.maximum.min(self.work.max_bytes));
                if let Err(error) = self.work.allocation(capacity) {
                    self.interrupted = Some(error);
                    return Err(io::Error::other("analysis allocation refused"));
                }
                if self
                    .bytes
                    .try_reserve_exact(capacity - self.bytes.len())
                    .is_err()
                {
                    self.interrupted = Some(super::topics::Error::Budget);
                    return Err(io::Error::other("analysis allocation refused"));
                }
                if let Err(error) = self.work.allocation(self.bytes.capacity()) {
                    self.interrupted = Some(error);
                    return Err(io::Error::other("analysis allocation refused"));
                }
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
        if let Some(error) = output.interrupted {
            super::work_failure(error, timeout)
        } else if output.overflow {
            dispatch::failure(
                Code::ResultTooLarge,
                "Analysis exceeds the response transport budget. Narrow or sample the selection.",
            )
        } else {
            dispatch::failure(Code::WorkerFailed, "Analysis could not be encoded.")
        }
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
    fn insights_output_admits_capacity_within_remaining_live_allocation_budget() {
        let signal = AtomicBool::new(false);
        for length in [100, 4096, 10_000] {
            let value = "x".repeat(length);
            let exact = serde_json::to_vec(&value).unwrap();
            let work = Work {
                deadline: Instant::now() + Duration::from_secs(2),
                cancelled: &signal,
                max_bytes: exact.len(),
            };
            let result = bounded(&value, 64 * 1024, &work, Code::Deadline).unwrap();
            assert_eq!(result, exact);
            assert!(result.capacity() <= work.max_bytes);
            let error = bounded(
                &value,
                64 * 1024,
                &Work {
                    max_bytes: exact.len() - 1,
                    ..work
                },
                Code::Deadline,
            )
            .unwrap_err();
            let error: serde_json::Value = serde_json::from_slice(&error).unwrap();
            assert_eq!(error["error"]["code"], "result_too_large");
        }
    }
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
    fn insights_topics_requested_bound_counts_the_complete_success_envelope() {
        let cases: serde_json::Value =
            serde_json::from_slice(include_bytes!("topics_result/goldens.json")).unwrap();
        let mut result: Result =
            serde_json::from_value(cases["cases"][0]["expected"].clone()).unwrap();
        // Find the exact complete bound, including the digits of the bound
        // recorded in provenance, using the genuine full fitted-result fixture.
        for _ in 0..3 {
            let size = serde_json::to_vec(&serde_json::json!({"ok":true,"result":&result}))
                .unwrap()
                .len();
            let Result::Topics { provenance, .. } = &mut result else {
                panic!("topics fixture")
            };
            provenance.request.limits.max_response_bytes = u32::try_from(size).unwrap();
        }
        let signal = AtomicBool::new(false);
        let work = Work {
            deadline: Instant::now() + Duration::from_secs(2),
            cancelled: &signal,
            max_bytes: 4 * 1024 * 1024,
        };
        let exact = encode(&result, &work, Code::AnalysisTimeout).unwrap();
        let Result::Topics { provenance, .. } = &mut result else {
            panic!("topics fixture")
        };
        assert_eq!(
            exact.len(),
            provenance.request.limits.max_response_bytes as usize
        );
        provenance.request.limits.max_response_bytes -= 1;
        let refused = encode(&result, &work, Code::AnalysisTimeout).unwrap_err();
        let refused: serde_json::Value = serde_json::from_slice(&refused).unwrap();
        assert_eq!(refused["error"]["code"], "result_too_large");
        assert!(refused.get("result").is_none());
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
