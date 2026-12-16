//! `mash mcp` as a front: a session that lives through upgrades of the
//! program it runs. This executable plays three parts: the tests, the front
//! under test (`front`), and the back ends it starts (`__mcp-back-end`),
//! whose build a file beside the installed copy names.
use client::{Installation, is_error, texts};
use libtest_mimic::{Arguments, Failed, Trial};
use serde_json::json;
use std::process::ExitCode;

mod client;
mod fake;

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some(mash_mcp::front::BACK_END) => return fake::serve(),
        Some("front") => return front(),
        _ => {}
    }
    let mut arguments = Arguments::from_args();
    // Tests copy this executable and run the copies; one at a time keeps a
    // copy from being open for writing in a process another test forks.
    arguments.test_threads = Some(1);
    let trials = [
        (
            "an_upgrade_lets_running_calls_finish_then_serves_the_new_build",
            upgrade as fn(),
        ),
        (
            "a_broken_upgrade_is_reported_and_the_running_build_kept_with_a_note",
            broken_upgrade,
        ),
        (
            "a_back_end_that_dies_fails_its_calls_and_the_next_call_starts_another",
            crash,
        ),
        (
            "a_session_that_starts_broken_recovers_once_mash_is_repaired",
            starts_broken,
        ),
    ]
    .into_iter()
    .map(|(name, test)| Trial::test(name, move || run(test)).with_ignored_flag(cfg!(not(unix))))
    .collect();
    libtest_mimic::run(&arguments, trials).exit_code()
}

fn run(test: fn()) -> Result<(), Failed> {
    std::panic::catch_unwind(test).map_err(|panic| {
        panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()))
            .unwrap_or_default()
            .into()
    })
}

fn front() -> ExitCode {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let paths = mash_app::core::Paths {
        config: None,
        models_dir: None,
    };
    match runtime.block_on(mash_mcp::run(paths, mash_mcp::Offered::All)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", error.error.message);
            ExitCode::FAILURE
        }
    }
}

fn upgrade() {
    let installed = Installation::new(fake::ONE);
    let mut client = installed.start();
    let started = client.initialize();
    assert_eq!(
        started["result"]["capabilities"]["tools"]["listChanged"],
        true
    );
    assert_eq!(started["result"]["serverInfo"]["version"], fake::ONE);
    let listed = client.list(1);
    assert_eq!(listed, ["help", "slow", "write", "crash", "mash_call"]);

    // A write and a read are running when the new build is installed.
    client.call(2, "write", &json!({"name": "before", "ms": 800}));
    client.send(
        &json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
        "name": "slow", "arguments": {"ms": 800}, "_meta": {"progressToken": "p"}}}),
    );
    std::thread::sleep(std::time::Duration::from_millis(200));
    installed.install(fake::TWO);
    // A write, and a call through mash_call, arrive during the swap.
    client.call(4, "write", &json!({"name": "during"}));
    client.call(5, "mash_call", &json!({"tool": "help"}));

    assert_eq!(texts(&client.answer(2)), ["v1 wrote before"]);
    assert_eq!(texts(&client.answer(3)), ["v1 slow"]);
    assert_eq!(texts(&client.answer(4)), ["v2 wrote during"]);
    assert_eq!(texts(&client.answer(5)), ["fake v2"]);
    assert!(
        client
            .position(|message| message["method"] == "notifications/progress"
                && message["params"]["progressToken"] == "p")
            .is_some()
    );
    let answered = |id: u64| move |message: &serde_json::Value| message["id"] == id;
    let changed = client
        .position(|message| message["method"] == "notifications/tools/list_changed")
        .expect("the client is told the tools changed");
    assert!(client.position(answered(2)).unwrap() < changed);
    assert!(client.position(answered(3)).unwrap() < changed);
    assert!(changed < client.position(answered(4)).unwrap());
    assert_eq!(client.changed(), 1);
    assert_eq!(installed.writes(), "v1 before\nv2 during\n");

    let listed = client.list(6);
    assert_eq!(
        listed,
        ["help", "slow", "write", "crash", "fresh", "mash_call"]
    );
    client.call(7, "fresh", &json!({}));
    assert_eq!(texts(&client.answer(7)), ["v2 fresh"]);
    client.call(8, "mash_call", &json!({"tool": "fresh", "arguments": {}}));
    assert_eq!(texts(&client.answer(8)), ["v2 fresh"]);
    client.call(9, "mash_call", &json!({"tool": "mash_call"}));
    let refused = client.answer(9);
    assert!(is_error(&refused));
    assert_eq!(
        refused["result"]["structuredContent"]["error"]["kind"],
        "usage"
    );
    // A call still running when the client closes its input is answered.
    client.call(10, "slow", &json!({"ms": 300}));
    client.close_input();
    assert_eq!(texts(&client.answer(10)), ["v2 slow"]);
    client.close();
}

fn broken_upgrade() {
    let installed = Installation::new(fake::ONE);
    let mut client = installed.start();
    client.initialize();
    client.call(1, "help", &json!({}));
    assert_eq!(texts(&client.answer(1)), ["fake v1"]);

    installed.install(fake::BROKEN);
    client.call(2, "help", &json!({}));
    let refused = client.answer(2);
    assert!(is_error(&refused), "{refused}");
    let reason = &texts(&refused)[0];
    assert!(reason.contains(fake::BROKEN_MESSAGE), "{reason}");
    assert!(reason.contains("exit status"), "{reason}");
    assert!(reason.contains("already running is kept"), "{reason}");
    assert_eq!(
        refused["result"]["structuredContent"]["error"]["kind"],
        "internal"
    );

    client.call(3, "help", &json!({}));
    let kept = texts(&client.answer(3));
    assert_eq!(kept[0], "fake v1");
    assert!(kept[1].contains("failed to start"), "{kept:?}");
    assert_eq!(client.changed(), 0);

    installed.install(fake::TWO);
    client.call(4, "help", &json!({}));
    assert_eq!(texts(&client.answer(4)), ["fake v2"]);
    assert_eq!(client.changed(), 1);
    client.close();
}

fn crash() {
    let installed = Installation::new(fake::ONE);
    let mut client = installed.start();
    client.initialize();
    client.call(1, "crash", &json!({}));
    let failed = client.answer(1);
    assert!(is_error(&failed));
    assert!(texts(&failed)[0].contains("stopped while this call was running"));
    client.call(2, "help", &json!({}));
    assert_eq!(texts(&client.answer(2)), ["fake v1"]);
    client.close();
}

fn starts_broken() {
    let installed = Installation::new(fake::BROKEN);
    let mut client = installed.start();
    let started = client.initialize();
    let instructions = started["result"]["instructions"].as_str().unwrap();
    assert!(
        instructions.contains(fake::BROKEN_MESSAGE),
        "{instructions}"
    );
    assert_eq!(client.list(1), ["mash_call"]);
    client.call(2, "mash_call", &json!({"tool": "help"}));
    let refused = client.answer(2);
    assert!(is_error(&refused));
    assert!(texts(&refused)[0].contains(fake::BROKEN_MESSAGE));

    installed.install(fake::ONE);
    client.call(3, "mash_call", &json!({"tool": "help"}));
    assert_eq!(texts(&client.answer(3)), ["fake v1"]);
    assert_eq!(client.changed(), 1);
    client.close();
}
