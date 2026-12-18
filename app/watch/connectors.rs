use mash_protocol::connectors::manifest::Connector;
use std::{path::PathBuf, time::Duration};
use tokio::{sync::mpsc::Sender, task::JoinHandle};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Spec {
    pub(crate) connector: Connector,
    pub(crate) roots: Vec<PathBuf>,
}

/// Keep subscriptions across indexing passes. A new task rejoins the
/// reconciliation loop after a failed connection without holding up a pass.
#[derive(Default)]
pub(super) struct Subscriptions {
    active: Vec<(Spec, JoinHandle<()>)>,
}

impl Subscriptions {
    pub(super) fn replace(&mut self, plan: Vec<Spec>, dirty: &Sender<()>) {
        self.active.retain(|(spec, task)| {
            if plan.contains(spec) {
                true
            } else {
                task.abort();
                false
            }
        });
        for spec in plan {
            if self.active.iter().all(|(active, _)| active != &spec) {
                let task = tokio::spawn(watch(spec.clone(), dirty.clone()));
                self.active.push((spec, task));
            }
        }
    }
}

impl Drop for Subscriptions {
    fn drop(&mut self) {
        for (_, task) in &self.active {
            task.abort();
        }
    }
}

async fn watch(spec: Spec, dirty: Sender<()>) {
    while !dirty.is_closed() {
        match pump(&spec, &dirty).await {
            Ok(()) => break,
            Err(error) => tracing::warn!(
                connector = %spec.connector.id,
                error = %error.error.message,
                "connector watch interrupted"
            ),
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}

async fn pump(spec: &Spec, dirty: &Sender<()>) -> Result<(), crate::AppError> {
    let mut process = spec.connector.start(spec.roots.clone(), false).await?;
    if !process.supports_watch() {
        return process.stop().await;
    }
    process.subscribe().await?;
    // Cover writes between process startup and subscription, including
    // writes made while a crashed subscription was reconnecting.
    let _ = dirty.try_send(());
    while !dirty.is_closed() {
        if process.wait_for_change().await? && dirty.send(()).await.is_err() {
            break;
        }
    }
    process.stop().await
}
