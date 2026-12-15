use super::*;

/// A history location that is absolute on the host running the test, as
/// configured roots must be.
fn home(name: &str) -> PathBuf {
    PathBuf::from(if cfg!(windows) { r"C:\h" } else { "/h" }).join(name)
}

fn file() -> String {
    format!(
        "version = 1\n\n[providers.codex]\nroots = ['{}']\n\n[index]\nall_history = true\n\n[views.query]\nlimit = 7\n",
        home("codex").display()
    )
}

fn detected() -> ProviderRoots {
    ProviderRoots::from([(Provider::ClaudeCode, vec![home("claude")])])
}

fn change(text: &str) -> Change {
    Change {
        revision: revision(text),
        agents: BTreeMap::new(),
        since_days: None,
        memory_capture: true,
        hide_credentials: crate::redaction::Settings::default(),
        assistant: None,
        time_zone: None,
    }
}

fn setup(text: &str, base_url: &str, key: &str) -> AssistantSetup {
    AssistantSetup {
        revision: revision(text),
        base_url: Some(base_url.into()),
        model: Some("anthropic/claude-haiku-5.5".into()),
        key: key.into(),
    }
}

#[test]
fn the_assistant_can_be_set_up_with_a_key_saved_under_its_variable() {
    let unset = |_: &str| false;
    let text = file();
    let (updated, name) = assistant_revision(
        &text,
        &setup(&text, "https://openrouter.ai/api/v1", " sk-1 "),
        unset,
    )
    .unwrap();
    assert_eq!(name, "MASH_ASSISTANT_KEY");
    let view = describe(Path::new("/c.toml"), &updated, &detected()).unwrap();
    assert_eq!(
        view.assistant,
        Some(Assistant {
            enabled: true,
            model: "anthropic/claude-haiku-5.5".into(),
            reflection_model: None,
            annotate: Some(false),
            background: Some(BackgroundSetting::of(None)),
        })
    );
    // The key itself never goes into the file.
    assert!(!updated.contains("sk-1"));
    // A file that already names the key's variable keeps that name.
    let named = format!(
        "{}\n[assistant]\nbase_url = 'https://x.test/v1'\ntoken_env = 'KEY'\nmodel = 'a/b'\nreasoning_effort = 'low'\nreflection_max_tokens = 100000\nenabled = false\n",
        file()
    );
    let (_, name) = assistant_revision(
        &named,
        &setup(&named, "https://openrouter.ai/api/v1", "k"),
        unset,
    )
    .unwrap();
    assert_eq!(name, "KEY");
    // A new key alone keeps the configured service and model, and turns Mashy on.
    let key_only = AssistantSetup {
        revision: revision(&named),
        base_url: None,
        model: None,
        key: "k2".into(),
    };
    let (updated, _) = assistant_revision(&named, &key_only, unset).unwrap();
    assert!(updated.contains("https://x.test/v1") && updated.contains("a/b"));
    assert_eq!(
        super::super::document::parse_document(updated.as_bytes())
            .unwrap()
            .assistant
            .unwrap()
            .reflection_max_tokens(),
        100_000
    );
    assert_eq!(
        super::super::document::parse_document(updated.as_bytes())
            .unwrap()
            .assistant
            .unwrap()
            .reasoning_effort,
        Some(super::super::ReasoningEffort::Low)
    );
    let view = describe(Path::new("/c.toml"), &updated, &detected()).unwrap();
    assert_eq!(
        view.assistant.map(|assistant| assistant.enabled),
        Some(true)
    );
    // Without a configured service, a key alone is not enough.
    let bare = AssistantSetup {
        revision: revision(&text),
        base_url: None,
        model: None,
        key: "k".into(),
    };
    assert!(assistant_revision(&text, &bare, unset).is_err());
}

#[test]
fn setting_the_assistant_up_refuses_what_would_not_work() {
    let unset = |_: &str| false;
    let text = file();
    let good = "https://openrouter.ai/api/v1";
    for key in ["", "  ", "two\nlines"] {
        assert!(assistant_revision(&text, &setup(&text, good, key), unset).is_err());
    }
    // A plain-HTTP service away from this machine would send the key in the clear.
    assert!(assistant_revision(&text, &setup(&text, "http://example.com/v1", "k"), unset).is_err());
    // A variable set for the dashboard would be used instead of the saved key.
    assert!(assistant_revision(&text, &setup(&text, good, "k"), |_: &str| true).is_err());
    // An edit made elsewhere in between is not overwritten.
    let mut stale = setup(&text, good, "k");
    stale.revision = "old".into();
    assert!(assistant_revision(&text, &stale, unset).is_err());
}

#[test]
fn the_assistant_is_switched_and_given_a_model_only_where_one_is_configured() {
    let with = format!(
        "{}\n[assistant]\nbase_url = 'https://openrouter.ai/api/v1'\ntoken_env = 'KEY'\nmodel = 'a/b'\nreflection_max_tokens = 100000\n",
        file()
    );
    let view = describe(Path::new("/c.toml"), &with, &detected()).unwrap();
    assert_eq!(
        view.assistant,
        Some(Assistant {
            enabled: true,
            model: "a/b".into(),
            reflection_model: None,
            annotate: Some(false),
            background: Some(BackgroundSetting::of(None)),
        })
    );
    let mut request = change(&with);
    request.assistant = Some(Assistant {
        enabled: false,
        model: "c/d".into(),
        reflection_model: Some("e/f".into()),
        annotate: Some(true),
        background: Some(BackgroundSetting::of(None)),
    });
    let updated = revise(&with, &request, &detected()).unwrap();
    assert_eq!(
        super::super::document::parse_document(updated.as_bytes())
            .unwrap()
            .assistant
            .unwrap()
            .reflection_max_tokens(),
        100_000
    );
    let view = describe(Path::new("/c.toml"), &updated, &detected()).unwrap();
    assert_eq!(view.assistant, request.assistant);
    // The service and the key's name are kept as written, and the service
    // on this computer is let annotate with them.
    assert!(updated.contains("openrouter.ai") && updated.contains("KEY"));
    assert!(
        super::super::document::parse_document(updated.as_bytes())
            .unwrap()
            .assistant
            .unwrap()
            .annotate
    );
    // A change that leaves the assistant out leaves it as it is.
    let kept = revise(&updated, &change(&updated), &detected()).unwrap();
    let view = describe(Path::new("/c.toml"), &kept, &detected()).unwrap();
    assert_eq!(view.assistant, request.assistant);
    // An empty model name is refused, and so is an assistant the file lacks.
    let mut unnamed = change(&with);
    unnamed.assistant = Some(Assistant {
        enabled: true,
        model: " ".into(),
        reflection_model: None,
        annotate: Some(false),
        background: Some(BackgroundSetting::of(None)),
    });
    assert!(revise(&with, &unnamed, &detected()).is_err());
    unnamed.assistant = Some(Assistant {
        enabled: true,
        model: "c/d".into(),
        reflection_model: Some(" ".into()),
        annotate: Some(false),
        background: Some(BackgroundSetting::of(None)),
    });
    assert!(revise(&with, &unnamed, &detected()).is_err());
    // Null leaves Your month to Mashy's own model.
    let mut own = change(&updated);
    own.assistant = Some(Assistant {
        enabled: true,
        model: "c/d".into(),
        reflection_model: None,
        annotate: Some(false),
        background: Some(BackgroundSetting::of(None)),
    });
    let cleared = revise(&updated, &own, &detected()).unwrap();
    assert!(!cleared.contains("reflection_model"));
    let view = describe(Path::new("/c.toml"), &cleared, &detected()).unwrap();
    assert_eq!(view.assistant, own.assistant);
    let file = &file();
    assert!(
        describe(Path::new("/c.toml"), file, &detected())
            .unwrap()
            .assistant
            .is_none()
    );
    let mut absent = change(file);
    absent.assistant = request.assistant.clone();
    assert!(revise(file, &absent, &detected()).is_err());
}

#[test]
fn a_change_edits_only_what_it_names_and_keeps_the_rest_of_the_file() {
    let file = &file();
    let mut request = change(file);
    request.agents = BTreeMap::from([(Provider::ClaudeCode, true)]);
    request.since_days = Some(30);
    request.memory_capture = false;
    request.hide_credentials.publication = false;
    let updated = revise(file, &request, &detected()).unwrap();
    let view = describe(Path::new("/c.toml"), &updated, &detected()).unwrap();
    assert!(view.agents[&Provider::Codex].indexed);
    assert!(view.agents[&Provider::ClaudeCode].indexed);
    assert_eq!(view.agents[&Provider::ClaudeCode].roots, [home("claude")]);
    assert_eq!(view.since_days, Some(30));
    assert!(!view.memory_capture);
    assert!(view.hide_credentials.output && !view.hide_credentials.publication);
    // A setting the page does not offer survives the rewrite.
    assert!(updated.contains("limit = 7"));
}

#[test]
fn the_home_time_zone_is_set_and_cleared_against_the_file() {
    let file = &file();
    let mut request = change(file);
    request.time_zone = Some("Asia/Ho_Chi_Minh".into());
    let updated = revise(file, &request, &detected()).unwrap();
    assert!(updated.contains("[analytics]\ntime_zone = \"Asia/Ho_Chi_Minh\""));
    let view = describe(Path::new("/c.toml"), &updated, &detected()).unwrap();
    assert_eq!(view.home_time_zone.time_zone, "Asia/Ho_Chi_Minh");
    assert_eq!(
        view.home_time_zone.source,
        crate::config::HomeTimeZoneSource::Configured
    );
    // Cleared, the machine's own zone is used again and the key is gone.
    let cleared = revise(&updated, &change(&updated), &detected()).unwrap();
    assert!(!cleared.contains("time_zone"));
    let view = describe(Path::new("/c.toml"), &cleared, &detected()).unwrap();
    assert_ne!(
        view.home_time_zone.source,
        crate::config::HomeTimeZoneSource::Configured
    );
    let mut unknown = change(file);
    unknown.time_zone = Some("Asia/Atlantis".into());
    let error = revise(file, &unknown, &detected()).unwrap_err();
    assert!(error.error.message.contains("IANA time zone"));
}

#[test]
fn an_agent_with_no_history_here_is_offered_nothing_and_cannot_be_turned_on() {
    let file = &file();
    let view = describe(Path::new("/c.toml"), file, &detected()).unwrap();
    assert!(!view.agents.contains_key(&Provider::Cursor));
    assert!(!view.agents[&Provider::ClaudeCode].indexed);
    let mut request = change(file);
    request.agents = BTreeMap::from([(Provider::Cursor, true)]);
    let error = revise(file, &request, &detected()).unwrap_err();
    assert!(error.error.message.contains("no cursor history"));
}

#[test]
fn stale_or_unusable_changes_leave_the_file_alone() {
    let file = &file();
    let mut stale = change(file);
    stale.revision = revision("something else");
    assert!(
        revise(file, &stale, &detected())
            .unwrap_err()
            .error
            .message
            .contains("changed since")
    );
    let mut none = change(file);
    none.agents = BTreeMap::from([(Provider::Codex, false)]);
    assert!(
        revise(file, &none, &detected())
            .unwrap_err()
            .error
            .message
            .contains("at least one")
    );
    let mut days = change(file);
    days.since_days = Some(0);
    assert!(revise(file, &days, &detected()).is_err());
}

#[test]
fn applying_keeps_the_previous_file_beside_the_new_one() {
    let file = &file();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("config.toml");
    std::fs::write(&path, file).unwrap();
    let mut request = change(file);
    request.since_days = Some(7);
    // Detection reads this machine; the change names no agent, so it is unused.
    let view = apply(&path, &request).unwrap();
    assert_eq!(view.since_days, Some(7));
    assert_ne!(view.revision, revision(file));
    assert_eq!(
        std::fs::read_to_string(root.path().join("config.toml.previous")).unwrap(),
        *file
    );
}

#[test]
fn background_annotation_is_switched_with_its_limits_and_needs_annotation() {
    let with = format!(
        "{}\n[assistant]\nbase_url = 'https://openrouter.ai/api/v1'\ntoken_env = 'KEY'\nmodel = 'a/b'\nannotate = true\n",
        file()
    );
    let on = BackgroundSetting {
        on: true,
        daily_token_limit: 50_000,
        monthly_token_limit: 900_000,
        idle_minutes: 30,
        daily_cost_limit_usd: Some(0.5),
        monthly_cost_limit_usd: None,
    };
    let mut request = change(&with);
    request.assistant = Some(Assistant {
        enabled: true,
        model: "a/b".into(),
        reflection_model: None,
        annotate: Some(true),
        background: Some(on),
    });
    let updated = revise(&with, &request, &detected()).unwrap();
    let parsed = super::super::document::parse_document(updated.as_bytes())
        .unwrap()
        .assistant
        .unwrap()
        .background
        .unwrap();
    assert_eq!(
        (
            parsed.daily_token_limit,
            parsed.monthly_token_limit,
            parsed.idle_minutes,
            parsed.daily_cost_limit_usd
        ),
        (50_000, 900_000, 30, Some(0.5))
    );
    let view = describe(Path::new("/c.toml"), &updated, &detected()).unwrap();
    assert_eq!(view.assistant.unwrap().background, Some(on));
    // A daily limit above the monthly one, or an idle time too short, is refused.
    for refused in [
        BackgroundSetting {
            daily_token_limit: 2_000_000,
            ..on
        },
        BackgroundSetting {
            idle_minutes: 1,
            ..on
        },
    ] {
        let mut bad = change(&updated);
        bad.assistant = Some(Assistant {
            background: Some(refused),
            ..request.assistant.clone().unwrap()
        });
        assert!(revise(&updated, &bad, &detected()).is_err(), "{refused:?}");
    }
    // Switching annotation off switches background annotation off with it.
    let mut off = change(&updated);
    off.assistant = Some(Assistant {
        annotate: Some(false),
        ..request.assistant.clone().unwrap()
    });
    let cleared = revise(&updated, &off, &detected()).unwrap();
    assert!(!cleared.contains("daily_token_limit"));
    // A file cannot opt in without annotation.
    let loose = format!(
        "{with}[assistant.background]\ndaily_token_limit = 5000\nmonthly_token_limit = 9000\n"
    )
    .replace("annotate = true\n", "");
    assert!(super::super::document::parse_document(loose.as_bytes()).is_err());
}
