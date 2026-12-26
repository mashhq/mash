use super::*;

/// Found on a machine whose 105 transcripts vanished: Claude Code's default
/// keeps a transcript 30 days, and Mash then dropped the chats they backed.
#[test]
fn short_claude_retention_is_a_warning_with_the_setting_that_changes_it() {
    let directory = tempfile::tempdir().unwrap();
    let settings = directory.path().join("settings.json");
    assert!(retention(None).is_none());
    // No file, or a file that does not name the setting, means the default.
    let unset = retention(Some(&settings)).unwrap();
    assert_eq!(unset.state, State::Warning);
    assert!(unset.summary.contains("30 days"));
    assert!(
        unset
            .repair
            .unwrap()
            .contains("\"cleanupPeriodDays\": 3650")
    );
    std::fs::write(&settings, r#"{"model":"x","cleanupPeriodDays":14}"#).unwrap();
    assert!(
        retention(Some(&settings))
            .unwrap()
            .summary
            .contains("14 days")
    );
    std::fs::write(&settings, r#"{"cleanupPeriodDays":3650}"#).unwrap();
    assert_eq!(retention(Some(&settings)).unwrap().state, State::Ok);
}

#[test]
fn a_report_is_unhealthy_only_when_it_holds_a_problem() {
    let warned = Response::new(vec![
        Finding::ok(Check::Index, "fine"),
        Finding::found(Check::Retention, State::Warning, "short"),
    ]);
    assert!(warned.healthy());
    assert_eq!((warned.problems, warned.warnings), (0, 1));
    let broken = Response::new(vec![Finding::found(
        Check::SearchService,
        State::Problem,
        "down",
    )]);
    assert!(!broken.healthy());
    let text = broken.text().unwrap();
    assert!(text.starts_with("Mash doctor: 1 problems, 0 warnings.\n"));
    assert!(text.contains("[problem] search-service: down"));
}

/// A stopped service that `mash services start` set up here is repaired by starting
/// it; one that runs elsewhere is not this computer's to start.
#[test]
fn a_stopped_service_started_here_is_repaired_with_mash_start() {
    let local = crate::core::host::default_connection();
    let mut here = crate::config::ServerConnection::from(&local);
    here.state = crate::config::ConnectionState::Unavailable;
    let repair = |server, local| connection(server, local).repair.unwrap();
    assert_eq!(
        repair(Some(&here), Some(local.api_url.as_str())),
        "mash services start"
    );
    assert!(repair(Some(&here), None).starts_with("Check the service address"));
    assert!(
        repair(Some(&here), Some("http://127.0.0.1:9999")).starts_with("Check the service address")
    );
    assert_eq!(repair(None, None), "mash init");
    assert_eq!(repair(None, Some(local.api_url.as_str())), "mash init");
}

/// A service outside this machine's protocol window names the side to upgrade.
#[test]
fn a_service_outside_the_protocol_window_names_which_side_to_upgrade() {
    use mash_model::service_protocol::{PROTOCOL, Service};
    let mut server =
        crate::config::ServerConnection::from(&crate::core::host::default_connection());
    server.state = crate::config::ConnectionState::Unavailable;
    server.message = Some("refused".into());
    server.service = Some(Service::observed(Some("0.0.1".into()), PROTOCOL - 1, 0));
    let older = connection(Some(&server), None);
    assert_eq!(older.state, State::Problem);
    assert!(
        older
            .repair
            .unwrap()
            .starts_with("Upgrade the Mash service at ")
    );
    assert_eq!(older.cause.as_deref(), Some("refused"));
    server.service = Some(Service::observed(
        Some("9.0.0".into()),
        PROTOCOL + 2,
        PROTOCOL + 1,
    ));
    let newer = connection(Some(&server), None).repair.unwrap();
    assert!(
        newer.starts_with("Upgrade Mash on this machine to 9.0.0 or later"),
        "{newer}"
    );
    // Inside the window, an unavailable service is the ordinary problem.
    server.service = Some(Service::observed(None, PROTOCOL, PROTOCOL));
    let down = connection(Some(&server), None).repair.unwrap();
    assert!(down.starts_with("Check the service address"));
}

#[test]
fn history_an_earlier_release_read_is_a_warning_naming_the_command_and_machine() {
    let reread = |here: bool, command: &str| crate::core::inspection::Reread {
        node_id: if here { "laptop" } else { "desktop" }.into(),
        sources: 3,
        total: 10,
        agents: std::collections::BTreeMap::new(),
        here,
        command: command.into(),
        summary: "3 of 10 sources were read by an earlier release of Mash.".into(),
    };
    let findings: Vec<Finding> = rereads(&[
        reread(true, "mash index --all-history"),
        reread(false, "mash index"),
    ])
    .collect();
    assert_eq!(findings.len(), 2);
    for finding in &findings {
        assert_eq!(
            (finding.check, finding.state),
            (Check::History, State::Warning)
        );
        assert!(finding.summary.contains("3 of 10 sources"));
        assert!(finding.cause.as_deref().unwrap().contains("differently"));
    }
    assert_eq!(
        findings[0].repair.as_deref(),
        Some("mash index --all-history")
    );
    assert_eq!(findings[1].repair.as_deref(), Some("mash index on desktop"));
}

#[test]
fn a_folder_under_addresses_that_are_not_one_project_is_named_with_what_joins_it() {
    use crate::projects::{Case, Seen};
    let seen = |key: &str, records: u64| Seen {
        key: key.into(),
        records,
    };
    let case = Case {
        node_id: "xenia".into(),
        folder: "/src/tool".into(),
        projects: vec![seen("github.com/sam/old", 3), seen("github.com/org/new", 1)],
    };
    let found = super::projects::findings(std::slice::from_ref(&case));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].check, Check::Projects);
    assert_eq!(found[0].state, State::Warning);
    assert_eq!(
        found[0].summary,
        "The folder /src/tool on xenia has chats under github.com/sam/old and now github.com/org/new. 3 records are saved under the earlier ones and are not recalled here."
    );
    let repair = found[0].repair.as_deref().unwrap();
    assert!(repair.contains("action join"), "{repair}");
    assert!(
        repair.contains(
            r#"identifier {"kind":"repository","address":"github.com/sam/old"} and project {"kind":"repository","address":"github.com/org/new"}"#
        ),
        "{repair}"
    );
    // A warning, never a problem: the report stays healthy.
    assert!(Response::new(found).healthy);

    let many = vec![case; 7];
    let found = super::projects::findings(&many);
    assert_eq!(found.len(), 6);
    assert!(found[5].summary.starts_with("2 more folders"));
    assert_eq!(super::projects::findings(&[]).len(), 0);
}

#[test]
fn records_under_a_folder_that_is_gone_are_named_with_how_to_link_or_move_them() {
    use crate::projects::Project;
    let project = |key: &str, records: u64| Project {
        key: key.into(),
        name: "notes".into(),
        colour: None,
        icon: None,
        aliases: Vec::new(),
        chats: 0,
        records,
    };
    let projects = [
        project("xenia:/old/notes", 4),
        project("xenia:/still/here", 2),
        project("xenia:/old/empty", 0),
        project("laptop:/old/notes", 1),
        project("github.com/sam/atlas", 9),
    ];
    let found = super::projects::moved(&projects, "xenia", |path| path == "/still/here");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].state, State::Warning);
    assert_eq!(
        found[0].summary,
        "4 records are saved under the folder /old/notes, which is no longer on this machine."
    );
    let repair = found[0].repair.as_deref().unwrap();
    assert!(
        repair.contains(
            r#"action join, identifier {"kind":"folder","node_id":"xenia","path":"/old/notes"}"#
        ),
        "{repair}"
    );
    assert!(
        repair.contains(r#"action move with from {"kind":"local_project","path":"/old/notes"}"#),
        "{repair}"
    );
}

#[test]
fn doctor_reports_connector_control_state_and_last_scan() {
    use mash_protocol::connectors::{
        control::ConnectorControl,
        report::{Report, Scan},
    };
    let status = |id: &str,
                  control: Option<ConnectorControl>,
                  report: Option<Report>,
                  package_error: Option<String>| {
        crate::core::inspection::connectors::ConnectorStatus {
            id: id.to_owned(),
            roots: Vec::new(),
            package_error,
            report,
            report_error: None,
            control,
            package_release: None,
        }
    };
    let enabled = ConnectorControl {
        enabled: true,
        generation: 2,
    };
    let findings = connectors::findings(&[
        status(
            "codex",
            Some(enabled),
            Some(Report {
                checked_at: 1_700_000_000,
                last_read_at: Some(1_700_000_000),
                scan: Scan::Complete,
            }),
            None,
        ),
        status(
            "claude-code",
            Some(ConnectorControl {
                enabled: false,
                generation: 1,
            }),
            None,
            None,
        ),
        status(
            "grok",
            Some(enabled),
            Some(Report {
                checked_at: 1_700_000_100,
                last_read_at: None,
                scan: Scan::Failed {
                    reason: "connector closed its pipe".into(),
                },
            }),
            None,
        ),
        status(
            "broken",
            Some(enabled),
            None,
            Some("invalid manifest".into()),
        ),
    ]);
    assert_eq!(findings.len(), 4);
    assert!(
        findings
            .iter()
            .all(|finding| finding.check == Check::Connectors)
    );
    assert_eq!(findings[0].state, State::Ok);
    assert!(findings[0].summary.contains("codex"));
    assert!(findings[0].summary.contains("generation 2"));
    assert!(
        findings[0]
            .summary
            .contains("last successful source read 2023-11-14")
    );
    assert_eq!(findings[1].state, State::Ok);
    assert!(findings[1].summary.contains("disabled"));
    assert_eq!(findings[2].state, State::Warning);
    assert_eq!(
        findings[2].cause.as_deref(),
        Some("connector closed its pipe")
    );
    assert_eq!(
        findings[2].repair.as_deref(),
        Some("mash connectors restart grok")
    );
    assert_eq!(findings[3].state, State::Problem);
    assert_eq!(findings[3].cause.as_deref(), Some("invalid manifest"));
}

#[test]
fn doctor_warns_once_when_connector_controls_cannot_be_read() {
    let findings = connectors::findings(&[crate::core::inspection::connectors::ConnectorStatus {
        id: "codex".into(),
        roots: Vec::new(),
        package_error: None,
        report: None,
        report_error: None,
        control: None,
        package_release: None,
    }]);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].state, State::Warning);
}
