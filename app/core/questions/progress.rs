//! A bounded latest-state channel shared by every surface. Slow readers
//! may miss intermediate states, never a draft reset or the latest parts.
//! Only checked parts enter this channel; raw model text stays in citing.
use super::answer::{Estimate, Part, StepResult, StepState};
use super::plan::Plan;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

tokio::task_local! {
    static CURRENT: Progress;
}

/// Carry a question sink through the typed operation facade. It is local
/// to the polled request, never shared with another concurrent tool call.
pub async fn scope<T>(progress: Progress, work: impl std::future::Future<Output = T>) -> T {
    CURRENT.scope(progress, work).await
}

pub(super) fn current() -> Progress {
    CURRENT.try_with(Clone::clone).unwrap_or_default()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "QuestionPhase")]
pub enum Phase {
    #[default]
    Planning,
    Running,
    Writing,
    Finished,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "QuestionStepProgressState")]
pub enum State {
    Queued,
    Running,
    Finished { result: StepState },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionStepProgress")]
pub struct Step {
    pub id: String,
    pub method: String,
    pub state: State,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionProgress")]
pub struct Snapshot {
    pub phase: Phase,
    pub interpretation: String,
    pub steps: Vec<Step>,
    pub estimate: Option<Estimate>,
    /// A replacement, never a delta. Correction or failure clears these.
    /// These parts have passed citation checks; the complete answer still
    /// has to pass schema and whole-draft validation before it is saved.
    pub parts: Vec<Part>,
}

/// No channel by default: ordinary callers incur no progress allocation.
#[derive(Clone, Default)]
pub struct Progress(Option<watch::Sender<Snapshot>>);

impl Progress {
    pub fn channel() -> (Self, watch::Receiver<Snapshot>) {
        let (sender, receiver) = watch::channel(Snapshot::default());
        (Self(Some(sender)), receiver)
    }

    pub(super) fn enabled(&self) -> bool {
        self.0.is_some()
    }

    fn update(&self, change: impl FnOnce(&mut Snapshot)) {
        if let Some(sender) = &self.0 {
            sender.send_modify(change);
        }
    }

    pub(super) fn plan(&self, plan: &Plan) {
        self.update(|snapshot| {
            snapshot.phase = Phase::Running;
            snapshot.interpretation.clone_from(&plan.interpretation);
            snapshot.steps = plan
                .steps
                .iter()
                .map(|step| Step {
                    id: step.id.clone(),
                    method: step.method.name().into(),
                    state: State::Queued,
                })
                .collect();
        });
    }

    pub(super) fn step(&self, id: &str, state: State) {
        self.update(|snapshot| {
            if let Some(step) = snapshot.steps.iter_mut().find(|step| step.id == id) {
                step.state = state;
            }
        });
    }

    pub(super) fn completed(&self, step: &StepResult) {
        self.step(&step.id, State::Finished { result: step.state });
    }

    pub(super) fn estimate(&self, estimate: &Estimate) {
        self.update(|snapshot| snapshot.estimate = Some(estimate.clone()));
    }

    pub(super) fn parts(&self, parts: Vec<Part>) {
        self.update(|snapshot| {
            snapshot.phase = Phase::Writing;
            snapshot.parts = parts;
        });
    }

    pub(super) fn finish(&self, success: bool) {
        self.update(|snapshot| {
            snapshot.phase = if success {
                Phase::Finished
            } else {
                Phase::Failed
            };
            if !success {
                snapshot.parts.clear();
            }
        });
    }
}
