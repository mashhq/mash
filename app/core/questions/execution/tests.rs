use super::*;
use crate::analytics::QueryScope;

mod concurrent;

fn configuration() -> (tempfile::TempDir, crate::config::ResolvedConfig) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("node.toml");
    std::fs::write(&path, "version=1\nproviders={}\n").unwrap();
    let configuration = crate::config::load(Some(&path)).unwrap();
    (directory, configuration)
}

fn plan(steps: &str) -> super::super::plan::Plan {
    serde_json::from_str(&format!(
        r#"{{"interpretation":"what is recorded","outcome":"answer","steps":{steps}}}"#
    ))
    .unwrap()
}

fn ask(plan: &super::super::plan::Plan) -> Ask<'_> {
    Ask {
        question: "What is recorded?",
        plan,
        approved: None,
        pricing: None,
        planning: super::super::estimate::Tokens::default(),
    }
}

#[tokio::test]
async fn failed_inputs_skip_dependent_reads_but_independent_steps_finish() {
    let (_directory, configuration) = configuration();
    let run = Run::new(&configuration, None, QueryScope::default(), "UTC".into());
    let plan = plan(
        r#"[{"id":"source","need":"saved","method":{"kind":"memory","words":[]}},
        {"id":"limited","need":"chosen chats","method":{"kind":"facts","facet":"friction","words":[],"chats_from":"source"}},
        {"id":"gap","need":"other evidence","method":{"kind":"unrecorded","what":"meetings"}}]"#,
    );
    plan.validate().unwrap();
    let mut failed = steps::begun(&plan.steps[0]);
    failed.state = StepState::Failed;
    let mut ran = Ran {
        steps: vec![failed],
        ..Ran::default()
    };
    super::run(&run, &ask(&plan), &mut ran, Pass::Lookups).await;
    assert_eq!(ran.steps.len(), 3);
    assert_eq!(
        ran.steps
            .iter()
            .find(|step| step.id == "limited")
            .unwrap()
            .state,
        StepState::Skipped
    );
    assert_eq!(
        ran.steps
            .iter()
            .find(|step| step.id == "gap")
            .unwrap()
            .state,
        StepState::Done
    );
    assert_eq!(ran.unrecorded, ["meetings"]);
}

#[tokio::test]
async fn identical_steps_share_one_execution() {
    let (_directory, configuration) = configuration();
    let run = Run::new(&configuration, None, QueryScope::default(), "UTC".into());
    let plan = plan(
        r#"[{"id":"first","need":"one gap","method":{"kind":"unrecorded","what":"meetings"}},
        {"id":"second","need":"the same gap","method":{"kind":"unrecorded","what":"meetings"}}]"#,
    );
    let mut ran = Ran::default();
    super::run(&run, &ask(&plan), &mut ran, Pass::Lookups).await;
    assert_eq!(ran.steps.len(), 2);
    assert!(ran.steps.iter().all(|step| step.state == StepState::Done));
    assert_eq!(ran.unrecorded, ["meetings"]);
}

#[test]
fn unresolved_or_failed_inputs_are_not_ready_evidence() {
    let plan = plan(
        r#"[{"id":"source","need":"saved","method":{"kind":"memory","words":[]}},
        {"id":"claims","need":"claims","method":{"kind":"extract","of":["source"],"focus":"choices"}}]"#,
    );
    let method = &plan.steps[1].method;
    assert_eq!(ready(method, &[]), None);
    for (state, expected) in [
        (StepState::Done, true),
        (StepState::Yours, true),
        (StepState::Failed, false),
        (StepState::Waiting, false),
        (StepState::Skipped, false),
    ] {
        let mut found = steps::begun(&plan.steps[0]);
        found.state = state;
        assert_eq!(ready(method, &[found]), Some(expected));
    }
}

#[test]
fn forks_share_unique_handles() {
    let (_directory, configuration) = configuration();
    let mut run = Run::new(&configuration, None, QueryScope::default(), "UTC".into());
    let mut sibling = run.fork();
    let first = run.item(super::super::lookups::blank());
    let second = sibling.item(super::super::lookups::blank());
    assert_ne!(first.handle, second.handle);
    assert_ne!(
        run.figure("one", 1.0, "chats").handle,
        sibling.figure("two", 2.0, "chats").handle
    );
}
