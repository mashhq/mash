//! Current activity, without predicted steps or provisional answer text.
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "DirectQuestionPhase")]
pub(super) enum Phase {
    Looking,
    #[default]
    Answering,
}

#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
#[schemars(rename = "DirectQuestionProgress")]
pub(super) struct Snapshot {
    pub phase: Phase,
    pub lookups: usize,
}

#[derive(Default)]
pub(super) struct Progress(Option<tokio::sync::watch::Sender<Snapshot>>);

impl Progress {
    pub(super) fn channel() -> (Self, tokio::sync::watch::Receiver<Snapshot>) {
        let (sender, receiver) = tokio::sync::watch::channel(Snapshot::default());
        (Self(Some(sender)), receiver)
    }

    pub(super) fn update(&self, phase: Phase, lookups: usize) {
        if let Some(sender) = &self.0 {
            sender.send_replace(Snapshot { phase, lookups });
        }
    }
}
