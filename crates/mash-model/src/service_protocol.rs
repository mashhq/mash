//! The version of the HTTP API between `mash` and `mash-server`, and the
//! window of versions on either side that still work together.
//!
//! Every request names the client's protocol and release; every answer names
//! the service's protocol, the oldest client protocol it still serves, and its
//! release. A service at protocol N serves clients at N and N − [`WINDOW`];
//! a client works with a service at its own protocol or newer, as long as that
//! service still serves it. So the service upgrades first and its machines may
//! follow one protocol behind. Within the window the API only grows: see
//! "Protocol versions" in `docs/internal/shared-api.md`.
use serde::{Deserialize, Serialize};

/// The protocol this build speaks. Raise it when the service starts to rely
/// on something older clients do not send, or must branch on what a client
/// understands, or when clients start to send something older services do
/// not take; never for a change only the service makes.
///
/// 2: ingestion takes `ObserveSources`, a batch of unchanged sources.
/// 3: source deltas may send `base.lineage`, a digest of the resulting ancestry.
/// 4: custom-agent history and exporter selectors; older clients receive native history only.
/// 5: optional custom-agent chat and message provenance.
/// 6: report requests opt in to per-question periods; older readers receive
/// only the legacy shape or an upgrade error for an all-history report.
/// 7: reusable question wording uses the `saved_questions` runtime operation;
/// retired planning operations return upgrade guidance without changing files.
/// 8: Grok Build history under the `grok` provider; older clients receive
/// history from the agents they know.
/// 9: ingestion accepts a bounded group of commands in one transaction;
/// older clients keep sending the original single-command requests.
/// 10: no release shipped at this protocol; the annotation removal passes
/// through it so the served window clears the last contract (protocol 9)
/// that contained the annotation API.
/// 11: the annotation API is removed: the /v1/annotations routes, the
/// stored-topics and chapters-names routes, the selection's topics and
/// subjects filters, chapter titles and summaries, and the graph's
/// chapter, topic and subject kinds and their relations. Clients at
/// protocol 9 or older are outside the window and receive upgrade
/// guidance rather than answers from a surface that is gone.
pub const PROTOCOL: u32 = 11;
pub const INGESTION_BATCH_PROTOCOL: u32 = 9;
/// How many protocols behind its own a service still serves clients.
pub const WINDOW: u32 = 1;
/// The oldest client protocol this build's service serves. A request without
/// a protocol header is protocol 0: a Mash from before protocol versions.
pub const OLDEST_CLIENT: u32 = PROTOCOL.saturating_sub(WINDOW);

/// The protocol a request's client or an answer's service speaks.
pub const PROTOCOL_HEADER: &str = "x-mash-protocol";
/// The oldest client protocol a service serves, on its answers.
pub const OLDEST_HEADER: &str = "x-mash-oldest-protocol";
/// The release of whoever sent the request or the answer.
pub const VERSION_HEADER: &str = "x-mash-version";

/// Where to read how to upgrade the service or a machine.
const GUIDE: &str = "https://getmash.io/upgrades/";

/// A Mash service as its answers describe it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "ServiceRelease")]
pub struct Service {
    /// Its release, such as `0.5.0`, when it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The protocol it speaks.
    pub protocol: u32,
    /// The oldest client protocol it serves.
    pub oldest_protocol: u32,
    /// Whether it serves this machine, and if not, which side to upgrade.
    pub compatibility: Compatibility,
}

/// Whether a client and a service work together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(rename = "ProtocolCompatibility")]
pub enum Compatibility {
    /// The client's protocol is inside the service's window.
    Compatible,
    /// The client is newer than the service: upgrade the service first.
    UpgradeService,
    /// The service no longer serves the client's protocol: upgrade the client.
    UpgradeClient,
}

/// Whether a service speaking `protocol` and serving clients from `oldest`
/// on serves a client speaking `client`.
pub const fn verdict(client: u32, oldest: u32, protocol: u32) -> Compatibility {
    if client > protocol {
        Compatibility::UpgradeService
    } else if client < oldest {
        Compatibility::UpgradeClient
    } else {
        Compatibility::Compatible
    }
}

/// A protocol header's value; `None` when it is not a number.
pub fn parse(value: &[u8]) -> Option<u32> {
    let text = std::str::from_utf8(value).ok()?;
    if text.is_empty() || text.len() > 9 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// A release named in a version header, kept only when it looks like one.
pub fn release(value: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(value).ok()?;
    (!text.is_empty()
        && text.len() <= 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+')))
    .then(|| text.to_owned())
}

fn named(version: Option<&str>, protocol: u32) -> String {
    match (version, protocol) {
        (_, 0) => "a Mash from before protocol versions (protocol 0)".to_owned(),
        (Some(version), _) => format!("Mash {version} (protocol {protocol})"),
        (None, _) => format!("protocol {protocol}"),
    }
}

impl Service {
    /// The service `host` answered for, as this build sees it.
    pub fn observed(version: Option<String>, protocol: u32, oldest_protocol: u32) -> Self {
        Self {
            compatibility: verdict(PROTOCOL, oldest_protocol, protocol),
            version,
            protocol,
            oldest_protocol,
        }
    }

    /// What this machine, running release `release`, says when the service
    /// at `host` does not serve it: both releases, both protocols, and which
    /// one to upgrade.
    pub fn refusal(&self, host: &str, release: &str) -> Option<String> {
        let this = named(Some(release), PROTOCOL);
        let service = named(self.version.as_deref(), self.protocol);
        match self.compatibility {
            Compatibility::Compatible => None,
            Compatibility::UpgradeService => Some(format!(
                "This machine runs {this}; the service at {host} runs {service}, which is older. Upgrade the service at {host} first, to Mash {release} or later: the service upgrades before its machines. See {GUIDE}"
            )),
            Compatibility::UpgradeClient => Some(format!(
                "This machine runs {this}; the service at {host} runs {service}, which serves machines at protocol {} or later. Upgrade Mash on this machine{}. See {GUIDE}#install-the-new-version",
                self.oldest_protocol,
                self.version
                    .as_deref()
                    .map_or_else(String::new, |version| format!(" to {version} or later")),
            )),
        }
    }

    /// Which side to upgrade, as `mash doctor` names the repair for this
    /// machine at release `release`.
    pub fn repair(&self, host: &str, release: &str) -> Option<String> {
        match self.compatibility {
            Compatibility::Compatible => None,
            Compatibility::UpgradeService => Some(format!(
                "Upgrade the Mash service at {host} to Mash {release} or later, then run mash doctor again."
            )),
            Compatibility::UpgradeClient => Some(format!(
                "Upgrade Mash on this machine{}, then run mash doctor again.",
                self.version
                    .as_deref()
                    .map_or_else(String::new, |version| format!(" to {version} or later"))
            )),
        }
    }
}

/// What a service at release `release` answers a client it does not serve.
/// A client that knows
/// protocols rebuilds its own guidance from the answer's headers; an older
/// one shows its own words for an incompatible schema.
pub fn service_refusal(
    client: u32,
    version: Option<&str>,
    release: &str,
) -> Option<crate::AppError> {
    refusal_by(client, version, release, (OLDEST_CLIENT, PROTOCOL))
}

fn refusal_by(
    client: u32,
    version: Option<&str>,
    release: &str,
    (oldest, protocol): (u32, u32),
) -> Option<crate::AppError> {
    let machine = named(version, client);
    let this = named(Some(release), protocol);
    match verdict(client, oldest, protocol) {
        Compatibility::Compatible => None,
        Compatibility::UpgradeService => Some(crate::AppError::schema(format!(
            "this machine runs {machine}, newer than this service's {this}: upgrade the service first. See {GUIDE}"
        ))),
        Compatibility::UpgradeClient => Some(crate::AppError::schema(format!(
            "this machine runs {machine}; this service runs {this} and serves machines at protocol {oldest} or later: upgrade Mash on this machine to {release} or later. See {GUIDE}#install-the-new-version"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::{Compatibility, PROTOCOL, Service, WINDOW, parse, release, verdict};

    #[test]
    fn a_service_serves_its_own_protocol_and_the_window_behind_it() {
        let n = 7;
        let oldest = n - WINDOW;
        assert_eq!(verdict(n, oldest, n), Compatibility::Compatible);
        assert_eq!(verdict(n - 1, oldest, n), Compatibility::Compatible);
        assert_eq!(verdict(n - 2, oldest, n), Compatibility::UpgradeClient);
        // A client newer than the service: the service upgrades first.
        assert_eq!(verdict(n + 1, oldest, n), Compatibility::UpgradeService);
    }

    #[test]
    fn a_client_works_with_a_service_one_protocol_ahead_and_refuses_an_older_one() {
        let ahead = Service::observed(Some("9.9.9".into()), PROTOCOL + 1, PROTOCOL + 1 - WINDOW);
        assert_eq!(ahead.compatibility, Compatibility::Compatible);
        assert!(ahead.refusal("xenia:8787", "0.5.0").is_none());

        let behind = Service::observed(Some("0.0.1".into()), PROTOCOL - 1, 0);
        assert_eq!(behind.compatibility, Compatibility::UpgradeService);
        let message = behind.refusal("xenia:8787", "0.5.0").unwrap();
        assert!(
            message.contains(&format!("(protocol {PROTOCOL})")),
            "{message}"
        );
        assert!(
            message.contains("Upgrade the service at xenia:8787 first"),
            "{message}"
        );

        let beyond = Service::observed(Some("9.9.9".into()), PROTOCOL + 2, PROTOCOL + 2 - WINDOW);
        assert_eq!(beyond.compatibility, Compatibility::UpgradeClient);
        let message = beyond.refusal("xenia:8787", "0.5.0").unwrap();
        assert!(message.contains("runs Mash 9.9.9"), "{message}");
        assert!(
            message.contains("Upgrade Mash on this machine to 9.9.9 or later"),
            "{message}"
        );
        assert!(
            beyond
                .repair("xenia:8787", "0.5.0")
                .unwrap()
                .contains("this machine")
        );
    }

    #[test]
    fn the_service_refuses_two_protocols_behind_and_a_newer_client_with_guidance() {
        assert!(super::service_refusal(super::OLDEST_CLIENT, None, "0.5.0").is_none());
        assert!(super::service_refusal(PROTOCOL, Some("0.5.0"), "0.5.0").is_none());
        let newer = super::service_refusal(PROTOCOL + 1, Some("9.9.9"), "0.5.0").unwrap();
        assert_eq!(newer.error.kind, crate::ErrorKind::SchemaIncompatible);
        assert!(newer.error.message.contains("upgrade the service first"));
        // A service at protocol 7 serves 6 and refuses 5.
        assert!(super::refusal_by(6, Some("0.6.0"), "0.7.0", (6, 7)).is_none());
        let refused = super::refusal_by(5, Some("0.5.0"), "0.7.0", (6, 7)).unwrap();
        assert_eq!(refused.error.kind, crate::ErrorKind::SchemaIncompatible);
        let message = refused.error.message;
        assert!(
            message.contains("this machine runs Mash 0.5.0 (protocol 5)"),
            "{message}"
        );
        assert!(
            message.contains("serves machines at protocol 6 or later"),
            "{message}"
        );
        assert!(
            message.contains("upgrade Mash on this machine"),
            "{message}"
        );
    }

    #[test]
    fn headers_are_read_only_when_they_are_well_formed() {
        assert_eq!(parse(b"1"), Some(1));
        assert_eq!(parse(b"12"), Some(12));
        for bad in [&b""[..], b"-1", b"1.0", b" 1", b"9999999999", b"\xff"] {
            assert_eq!(parse(bad), None);
        }
        assert_eq!(release(b"0.5.0-rc.1"), Some("0.5.0-rc.1".into()));
        assert_eq!(release(b"0.5 <b>"), None);
    }
}
