//! Contract fixtures at the JSON-RPC boundary, using the shipping front, tool
//! registry, dispatcher and presentation code. This executable doubles as the
//! child processes so SQL and Mashy opt-ins are local to the fixture session.
use mash_app::core::Paths;
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::PathBuf, process::ExitCode};
use wire::Wire;

mod analytics;
mod history;
mod maintenance;
mod records;
mod seed;
mod wire;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    if matches!(
        args.next().as_deref().and_then(std::ffi::OsStr::to_str),
        Some("fixture-front" | mash_mcp::front::BACK_END)
    ) {
        mash_mcp::front::back_end_arguments(std::env::args_os());
        assert_eq!(args.next().unwrap(), "--config");
        let config = args.next().map(PathBuf::from);
        assert_eq!(args.next().unwrap(), "--models-dir");
        let models_dir = args.next().map(PathBuf::from);
        assert!(args.next().is_none());
        return match runtime().block_on(mash_mcp::run(
            Paths { config, models_dir },
            mash_mcp::Offered::All,
        )) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{}", error.error.message);
                ExitCode::FAILURE
            }
        };
    }
    let args = libtest_mimic::Arguments::from_args();
    let trials = [
        (
            "local_tools_have_wire_contract_fixtures",
            local_contracts as fn(),
        ),
        (
            "service_tools_have_wire_contract_fixtures",
            service_contracts,
        ),
    ]
    .into_iter()
    .map(|(name, test)| {
        // The service trial needs disposable PostgreSQL and Qdrant
        // (MASH_TEST_*); without them it is ignored, and the service-level
        // verify entry (just test-mcp-service) runs it with --run-ignored.
        let service = name.starts_with("service_");
        libtest_mimic::Trial::test(name, move || {
            test();
            Ok(())
        })
        .with_ignored_flag(service)
    })
    .collect();
    libtest_mimic::run(&args, trials).exit_code()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

const LOCAL_TOOLS: [&str; 4] = ["help", "mash_call", "models_install", "ask_mashy"];

fn local_contracts() {
    runtime().block_on(async {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("node.toml");
        std::fs::write(&config, "version=1\nproviders={}\n").unwrap();
        let models = root.path().join("models");
        // A regular file fails model-install admission before it can download.
        std::fs::write(&models, "fixture file").unwrap();
        let mut wire = Wire::start(&config, &models).await;
        let tools = wire.request("tools/list", json!({})).await;
        assert_eq!(
            registry(),
            tool_names(&tools["result"]["tools"]),
            "the fixture session must expose the full registry"
        );
        let mut coverage = Coverage::default();
        let mut fixture = Fixture {
            wire: &mut wire,
            coverage: &mut coverage,
        };
        maintenance::local_tools(&mut fixture, &models).await;
        wire.close().await;
        // ask_mashy is exercised against a loopback fake of the assistant
        // route; it needs no deploy stack, so it belongs to this trial,
        // not the service one.
        maintenance::assistant(&mut coverage).await;
        coverage.check(&LOCAL_TOOLS.into_iter().map(str::to_owned).collect());
    });
}

fn service_contracts() {
    runtime().block_on(service_fixture());
}

async fn service_fixture() {
    let root = tempfile::tempdir().unwrap();
    let backend = mash_server::test_support::Service::start(root.path()).await;
    seed::history(&backend).await;
    let config = root.path().join("node.toml");
    let models = root.path().join("models");
    std::fs::write(&config, backend.configuration()).unwrap();
    let mut wire = Wire::start(&config, &models).await;

    let mut coverage = Coverage::default();
    let mut fixture = Fixture {
        wire: &mut wire,
        coverage: &mut coverage,
    };
    let source = history::exercise(&mut fixture).await;
    records::exercise(&mut fixture, &source).await;
    analytics::exercise(&mut fixture, &source).await;
    maintenance::exercise(&mut fixture, root.path(), &source).await;
    wire.close().await;
    backend.cleanup().await;

    let mut registered = registry();
    for tool in LOCAL_TOOLS {
        assert!(registered.remove(tool), "{tool} is no longer registered");
    }
    coverage.check(&registered);
}

fn registry() -> BTreeSet<String> {
    // Adjudicated against current main (T1 recovery): the pilot called a
    // static catalogue() that no longer exists; the console is now built
    // from Paths and the catalogue read through the mash_app trait.
    use mash_app::console::Console as _;
    let console = mash_mcp::console::Console::new(mash_app::core::Paths {
        config: None,
        models_dir: None,
    });
    let catalogue = serde_json::to_value(console.catalogue().unwrap()).unwrap();
    let mut registered = tool_names(&catalogue["tools"]);
    // The front adds this route outside the back-end registry.
    registered.insert("mash_call".to_owned());
    registered
}

fn tool_names(tools: &Value) -> BTreeSet<String> {
    let tools = tools.as_array().unwrap();
    let names = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect::<BTreeSet<_>>();
    assert_eq!(names.len(), tools.len(), "duplicate tool in catalogue");
    names
}

#[derive(Default)]
struct Coverage {
    well_formed: BTreeSet<String>,
    boundary: BTreeSet<String>,
}

impl Coverage {
    fn check(&self, tools: &BTreeSet<String>) {
        assert_eq!(*tools, self.well_formed, "well-formed request fixtures");
        assert_eq!(
            *tools, self.boundary,
            "malformed or boundary request fixtures"
        );
    }
}

struct Fixture<'a> {
    wire: &'a mut Wire,
    coverage: &'a mut Coverage,
}

impl Fixture<'_> {
    async fn call(&mut self, tool: &str, args: Value, failed: bool) -> Value {
        let params = if args.is_null() {
            json!({"name":tool})
        } else {
            json!({"name":tool,"arguments":args})
        };
        let reply = self.wire.request("tools/call", params).await;
        let result = &reply["result"];
        assert_eq!(result["isError"], failed, "{tool} {args}: {reply}");
        assert_eq!(result["content"][0]["type"], "text", "{tool}: {reply}");
        assert!(
            result["content"][0]["text"]
                .as_str()
                .is_some_and(|text| !text.is_empty()),
            "{tool}: {reply}"
        );
        result.clone()
    }

    async fn success(&mut self, tool: &str, args: Value) -> Value {
        let result = self.call(tool, args, false).await;
        assert!(result["structuredContent"].is_object(), "{tool}: {result}");
        self.coverage.well_formed.insert(tool.to_owned());
        result
    }

    async fn no_arguments(&mut self, tool: &str, stable_field: &str) -> Value {
        let result = self.success(tool, json!({})).await;
        let omitted = self.call(tool, Value::Null, false).await;
        let body = &result["structuredContent"];
        assert!(body.get(stable_field).is_some(), "{tool}: {body}");
        assert_eq!(
            body.get(stable_field),
            omitted["structuredContent"].get(stable_field),
            "{tool}: omitted arguments"
        );
        self.coverage.boundary.insert(tool.to_owned());
        body.clone()
    }

    async fn malformed(&mut self, tool: &str, args: Value) {
        let result = self.call(tool, args, true).await;
        assert!(
            result.get("structuredContent").is_none(),
            "{tool}: {result}"
        );
        assert!(
            result["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("failed to deserialize parameters"),
            "{tool}: {result}"
        );
        self.coverage.boundary.insert(tool.to_owned());
    }

    async fn usage(&mut self, tool: &str, args: Value, message: &str) {
        let result = self.call(tool, args, true).await;
        assert_error(tool, &result, "usage", false, message);
        self.coverage.boundary.insert(tool.to_owned());
    }

    /// A service usage refusal the shared client does not forward: its
    /// recognized-guidance allowlist (mash-protocol shared client) rebuilds
    /// only listed messages, so the boundary contract is the generic
    /// shared-index rejection. The pilot expected the server wording, which
    /// current main no longer surfaces at this boundary.
    async fn shared_error(&mut self, tool: &str, args: Value) {
        let result = self.call(tool, args, true).await;
        assert_error(
            tool,
            &result,
            "shared-index",
            false,
            "shared query was rejected; check the target, filters and time budget",
        );
        self.coverage.boundary.insert(tool.to_owned());
    }

    async fn data(&mut self, tool: &str, args: Value) -> Value {
        self.success(tool, args).await["structuredContent"].clone()
    }
}

fn assert_error(tool: &str, result: &Value, kind: &str, retryable: bool, message: &str) {
    let error = &result["structuredContent"]["error"];
    assert_eq!(error["kind"], kind, "{tool}: {result}");
    assert_eq!(error["retryable"], retryable, "{tool}: {result}");
    let text = error["message"].as_str().unwrap();
    assert!(
        !text.is_empty() && text.contains(message),
        "{tool}: {result}"
    );
}
