//! The front against its contract with back ends (`crates/mash-mcp/front.json`).
//! `cli/tests/front_contract.rs` holds the `mash` executable to the same file.
use super::*;
use std::path::PathBuf;

fn contract() -> Value {
    serde_json::from_str(include_str!("../../front.json")).unwrap()
}

#[test]
fn mash_call_is_exactly_the_contract_s() {
    assert_eq!(contract()["tools"], json!([mash_call_tool()]));
}

#[test]
fn back_ends_are_launched_only_as_the_contract_lists() {
    let contract = contract();
    assert_eq!(contract["launch"]["argument"], BACK_END);
    assert_eq!(
        contract["handshake"]["answer_within_seconds"],
        START_BOUND.as_secs()
    );
    let listed: Vec<&str> = contract["launch"]["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| option.as_str().unwrap())
        .collect();
    let paths = Paths {
        config: Some(PathBuf::from("/c/node.toml")),
        models_dir: Some(PathBuf::from("/m")),
    };
    for offered in [Offered::All, Offered::Lean] {
        let arguments = launch(&paths, offered);
        assert_eq!(arguments[0], BACK_END);
        for argument in &arguments[1..] {
            let argument = argument.to_str().unwrap();
            assert!(
                !argument.starts_with("--") || listed.contains(&argument),
                "{argument} is not in the contract"
            );
        }
    }
    assert_eq!(
        launch(
            &Paths {
                config: None,
                models_dir: None
            },
            Offered::All
        ),
        [OsString::from(BACK_END)]
    );
}

#[test]
fn a_back_end_command_line_is_mash_mcp_with_its_options() {
    let rewritten =
        back_end_arguments(["mash", BACK_END, "--lean", "--config", "x"].map(OsString::from));
    assert_eq!(
        rewritten.unwrap(),
        ["mash", "mcp", "--lean", "--config", "x"].map(OsString::from)
    );
    assert!(is_back_end());
    assert_eq!(
        back_end_arguments(["mash", "mcp"].map(OsString::from)),
        None
    );
    assert_eq!(back_end_arguments(["mash"].map(OsString::from)), None);
}
