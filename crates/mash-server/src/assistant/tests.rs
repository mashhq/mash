//! The gateway's rules on made-up requests: only the fields, models and
//! lookups Mash sends, a bounded reply, the service's reasoning effort, the
//! upstream's own dialect, and a group's limits held before anything is sent.
use super::forward::{Frames, deadline};
use super::request::Completion;
use super::spend::estimate;
use super::{Gateway, Route, dialect};
use mash_history::history::RunTotals;
use mash_llm::pricing::Pricing;
use mash_protocol::shared::server::configuration::{Assistant, GroupAssistant};
use serde_json::{Value, json};
use std::time::Duration;

fn config() -> Assistant {
    toml::from_str(
        "base_url='https://openrouter.ai/api/v1'\ntoken_env='MASH_TEST_ASSISTANT_KEY'\nmodel='fixture/chat'\nreflection_model='fixture/writer'\nreasoning_effort='high'\n[groups.personal]\nmonthly_token_limit=10000\nmonthly_cost_limit_usd=1.0\n[groups.work]\n",
    )
    .unwrap()
}

/// A streamed Mashy turn as Mash's model client builds it.
fn mashy() -> Value {
    json!({
        "model": "fixture/chat",
        "messages": [
            {"role": "system", "content": [{"type": "text", "text": "You answer from history."}]},
            {"role": "user", "content": "Which port does the fixture use?"},
            {"role": "assistant", "tool_calls": [{"id": "call-0", "type": "function",
                "function": {"name": "search", "arguments": "{\"query\":\"port\"}"}}]},
            {"role": "tool", "tool_call_id": "call-0", "content": "port 8080"}
        ],
        "tools": [{"type": "function", "function": {"name": "search", "description": "Search.",
            "parameters": {"type": "object"}}}],
        "tool_choice": "auto",
        "max_tokens": 8000,
        "stream": true,
        "stream_options": {"include_usage": true},
        "reasoning_effort": "low",
        "provider": {"require_parameters": true}
    })
}

fn checked(body: &Value) -> Result<Completion, String> {
    Completion::checked(&serde_json::to_vec(body).unwrap(), &config())
        .map_err(|error| error.error.message)
}

#[test]
fn provider_session_ids_are_only_added_by_the_service() {
    let mut untrusted = mashy();
    untrusted["session_id"] = json!("client-value");
    assert!(checked(&untrusted).is_err());

    let mut checked = checked(&mashy()).unwrap();
    checked.session_id = Some("service-value".into());
    assert_eq!(
        serde_json::to_value(checked).unwrap()["session_id"],
        "service-value"
    );
}

#[test]
fn a_request_as_mash_sends_it_passes_with_the_services_reasoning() {
    let completion = checked(&mashy()).unwrap();
    assert!(completion.streams());
    assert_eq!(completion.reply_tokens(), 8000);
    let forwarded = serde_json::to_value(&completion).unwrap();
    // OpenRouter reads its own `reasoning` object, not `reasoning_effort`.
    assert_eq!(forwarded["reasoning"], json!({"effort": "high"}));
    let mut expected = mashy();
    expected.as_object_mut().unwrap().remove("reasoning_effort");
    expected["reasoning"] = json!({"effort": "high"});
    assert_eq!(forwarded, expected);
    // A client's own `reasoning` is replaced too.
    let mut budgeted = mashy();
    budgeted.as_object_mut().unwrap().remove("reasoning_effort");
    budgeted["reasoning"] = json!({"max_tokens": 30_000});
    let forwarded = serde_json::to_value(checked(&budgeted).unwrap()).unwrap();
    assert_eq!(forwarded["reasoning"], json!({"effort": "high"}));
    // A client may turn reasoning off, in either field, but not raise it.
    for off in [
        json!({"reasoning_effort": "none"}),
        json!({"reasoning": {"effort": "none"}}),
    ] {
        let mut asked = mashy();
        asked.as_object_mut().unwrap().remove("reasoning_effort");
        for (key, value) in off.as_object().unwrap() {
            asked[key] = value.clone();
        }
        let forwarded = serde_json::to_value(checked(&asked).unwrap()).unwrap();
        assert_eq!(forwarded["reasoning"], json!({"effort": "none"}), "{off}");
    }
    // A configured budget is sent as OpenRouter's, and never with an effort.
    let budget: Assistant = toml::from_str(
        "base_url='https://openrouter.ai/api/v1'\ntoken_env='K'\nmodel='fixture/chat'\nmax_reasoning_tokens=2000\ngroups={}\n",
    )
    .unwrap();
    let forwarded = Completion::checked(&serde_json::to_vec(&mashy()).unwrap(), &budget).unwrap();
    let forwarded = serde_json::to_value(forwarded).unwrap();
    assert_eq!(forwarded["reasoning"], json!({"max_tokens": 2000}));
    assert!(forwarded.get("reasoning_effort").is_none());
    // Another service takes only `reasoning_effort`: a budget is not sent,
    // and a client's `reasoning` is removed.
    for (table, effort) in [
        ("reasoning_effort='low'\n", Some("low")),
        ("max_reasoning_tokens=2000\n", None),
    ] {
        let openai: Assistant = toml::from_str(&format!(
            "base_url='http://127.0.0.1:9/v1'\ntoken_env='K'\nmodel='fixture/chat'\n{table}groups={{}}\n"
        ))
        .unwrap();
        let forwarded =
            Completion::checked(&serde_json::to_vec(&budgeted).unwrap(), &openai).unwrap();
        let forwarded = serde_json::to_value(forwarded).unwrap();
        assert!(forwarded.get("reasoning").is_none(), "{table}");
        assert_eq!(
            forwarded.get("reasoning_effort").and_then(Value::as_str),
            effort,
            "{table}"
        );
        // Off reaches a service whose configuration names reasoning.
        let mut asked = mashy();
        asked["reasoning_effort"] = json!("none");
        let forwarded = Completion::checked(&serde_json::to_vec(&asked).unwrap(), &openai).unwrap();
        let forwarded = serde_json::to_value(forwarded).unwrap();
        assert_eq!(forwarded["reasoning_effort"], json!("none"), "{table}");
    }
    // One configured without reasoning is sent none, off or not.
    let plain: Assistant = toml::from_str(
        "base_url='http://127.0.0.1:9/v1'\ntoken_env='K'\nmodel='fixture/chat'\ngroups={}\n",
    )
    .unwrap();
    let mut asked = mashy();
    asked["reasoning_effort"] = json!("none");
    let forwarded = Completion::checked(&serde_json::to_vec(&asked).unwrap(), &plain).unwrap();
    assert!(
        serde_json::to_value(forwarded)
            .unwrap()
            .get("reasoning_effort")
            .is_none()
    );
    // A report section: the reflection model, a schema and the one lookup.
    let section = json!({
        "model": "fixture/writer",
        "messages": [{"role": "user", "content": "Write the summary."}],
        "tools": [{"type": "function", "function": {"name": "lookup", "description": "Look.",
            "parameters": {"type": "object"}, "strict": true}}],
        "tool_choice": "none",
        "response_format": {"type": "json_schema", "json_schema": {"name": "s", "strict": true, "schema": {}}},
        "max_completion_tokens": 24000,
        "stream": false
    });
    assert!(!checked(&section).unwrap().streams());
}

#[test]
fn a_request_mash_would_not_send_is_refused_and_says_why() {
    let with = |change: &dyn Fn(&mut Value)| {
        let mut body = mashy();
        change(&mut body);
        checked(&body).unwrap_err()
    };
    assert!(with(&|body| body["user"] = json!("someone")).contains("only the fields"));
    assert!(with(&|body| body["parallel_tool_calls"] = json!(true)).contains("only the fields"));
    assert!(
        with(&|body| body["messages"][1]["extra"] = json!(1)).contains("only the fields"),
        "unknown message field"
    );
    assert!(
        with(&|body| body["messages"][1]["role"] = json!("developer")).contains("only the fields")
    );
    assert!(with(&|body| body["model"] = json!("fixture/other")).contains("does not configure"));
    assert!(
        with(&|body| body["tools"][0]["function"]["name"] = json!("shell")).contains("\"shell\"")
    );
    assert!(
        with(&|body| body["tool_choice"] =
            json!({"type": "function", "function": {"name": "write_file"}}))
        .contains("\"write_file\"")
    );
    assert!(
        with(&|body| body["messages"][2]["tool_calls"][0]["function"]["name"] = json!("run"))
            .contains("\"run\"")
    );
    assert!(with(&|body| body["max_tokens"] = json!(24_001)).contains("1 to 24000"));
    assert!(with(&|body| body["max_tokens"] = json!(0)).contains("1 to 24000"));
    assert!(
        with(&|body| {
            body.as_object_mut().unwrap().remove("max_tokens");
        })
        .contains("allowance once")
    );
    assert!(with(&|body| body["max_completion_tokens"] = json!(10)).contains("allowance once"));
    assert!(with(&|body| body["messages"] = json!([])).contains("1 to 200"));
    assert!(
        with(&|body| body["messages"] =
            Value::Array(vec![json!({"role": "user", "content": "x"}); 201]))
        .contains("1 to 200")
    );
    assert!(checked(&json!("not a request")).is_err());
}

#[test]
fn only_the_configured_upstreams_dialect_is_served() {
    let gateway = Gateway::with_token(config(), "fixture-key");
    let service = gateway.service("personal").unwrap();
    let route = |name: &str| Route {
        dialect: name.to_owned(),
    };
    assert!(dialect(&service, &route("openrouter")).is_ok());
    let refused = dialect(&service, &route("openai")).unwrap_err();
    assert!(refused.error.message.contains("/v1/assistant/openrouter"));
    assert!(dialect(&service, &route("anything")).is_err());
    // A group the configuration does not name gets nothing.
    assert!(gateway.service("elsewhere").is_err());
    assert!(Gateway::default().service("personal").is_err());
}

#[test]
fn a_request_is_held_against_the_month_and_requests_in_flight() {
    let gateway = Gateway::with_token(config(), "fixture-key");
    let service = gateway.service("personal").unwrap();
    let spent = RunTotals {
        input_tokens: 4_000,
        output_tokens: 1_000,
        cost_usd: Some(0.2),
        cost_estimated: false,
    };
    let first = gateway
        .reserve("personal", &service, spent, None, 3_000)
        .unwrap();
    // 5,000 spent and 3,000 in flight: 2,000 more fit and 2,001 do not.
    let refused = gateway
        .reserve("personal", &service, spent, None, 2_001)
        .err()
        .unwrap();
    assert!(
        refused.error.message.contains("10000 tokens"),
        "{refused:?}"
    );
    let second = gateway
        .reserve("personal", &service, spent, None, 2_000)
        .unwrap();
    drop((first, second));
    assert!(gateway.reserved.lock().unwrap().is_empty());
    // With listed prices, the dearer rate must stay within the dollar limit.
    let price = Pricing {
        prompt: 0.000_01,
        completion: 0.000_2,
        cached_read: None,
    };
    let dear = gateway
        .reserve(
            "personal",
            &service,
            RunTotals::default(),
            Some(price),
            9_000,
        )
        .err()
        .unwrap();
    assert!(dear.error.message.contains("$1.00"), "{dear:?}");
    assert!(
        gateway
            .reserve(
                "personal",
                &service,
                RunTotals::default(),
                Some(price),
                5_000
            )
            .is_ok()
    );
    // A group without limits is held only to count what is in flight.
    let work = gateway.service("work").unwrap();
    assert_eq!(
        work.limits.monthly_token_limit,
        GroupAssistant::default().monthly_token_limit
    );
    let many = RunTotals {
        input_tokens: u64::MAX / 4,
        ..RunTotals::default()
    };
    assert!(gateway.reserve("work", &work, many, Some(price), 1).is_ok());
}

#[test]
fn a_streams_usage_is_read_from_its_last_frame_that_reports_tokens() {
    let mut frames = Frames::default();
    let usage = json!({"choices": [], "usage": {"prompt_tokens": 120, "completion_tokens": 30,
        "cost": 0.004, "completion_tokens_details": {"reasoning_tokens": 12},
        "prompt_tokens_details": {"cached_tokens": 96}}});
    let stream = format!(
        ": processing\n\ndata: {}\n\ndata: {usage}\n\ndata: [DONE]\n\n",
        json!({"choices": [{"delta": {"content": "port 8080"}}]})
    );
    // Split mid-line, as a stream's chunks are.
    let (head, tail) = stream.split_at(stream.len() / 2);
    frames.push(head.as_bytes());
    assert!(frames.usage.is_none());
    frames.push(tail.as_bytes());
    let usage = frames.usage.unwrap();
    assert_eq!(
        (usage.input_tokens, usage.output_tokens),
        (Some(120), Some(30))
    );
    assert_eq!(usage.accounting.charged_usd, Some(0.004));
    assert_eq!(usage.accounting.reasoning_tokens, Some(12));
    assert_eq!(usage.accounting.cached_input_tokens, Some(96));
}

#[test]
fn a_reply_has_time_in_step_with_its_allowance_within_bounds() {
    assert_eq!(deadline(8_000), Duration::from_secs(100));
    assert_eq!(deadline(1_000), Duration::from_secs(90));
    assert_eq!(deadline(24_000), Duration::from_mins(5));
    assert_eq!(deadline(100_000), Duration::from_secs(1_250));
    assert_eq!(deadline(u32::MAX), Duration::from_mins(21));
    assert_eq!(estimate(4_001, 100), 1_101);
}
