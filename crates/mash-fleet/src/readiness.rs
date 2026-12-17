//! Read-only release checks over the installed MCP's public contract.
use rmcp::model::CallToolResult;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Stamp {
    pub contract_fingerprint: String,
    #[serde(skip)]
    pub build_revision: String,
}

pub async fn expected(repository: &std::path::Path) -> Result<Stamp, String> {
    let bytes = std::fs::read(repository.join("plugins/mash/skills/history/contract.json"))
        .map_err(|_| "cannot read generated history contract stamp")?;
    let mut stamp: Stamp =
        serde_json::from_slice(&bytes).map_err(|_| "invalid history contract stamp")?;
    let revision = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        tokio::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(repository)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| "release identity lookup timed out")?
    .map_err(|_| "cannot read release identity")?;
    if !revision.status.success() {
        return Err("deployment repository has no verified Git revision".into());
    }
    String::from_utf8(revision.stdout)
        .map_err(|_| "invalid Git revision")?
        .trim()
        .clone_into(&mut stamp.build_revision);
    Ok(stamp)
}

#[derive(Deserialize)]
struct Runtime {
    build_revision: String,
    contract_fingerprint: String,
    contract_matches: Option<bool>,
}

#[derive(Deserialize)]
struct Help {
    runtime: Runtime,
}

pub fn help(result: &CallToolResult, expected: &Stamp) -> Result<(), String> {
    let help: Help = decode(result)?;
    if help.runtime.contract_matches != Some(true)
        || help.runtime.contract_fingerprint != expected.contract_fingerprint
        || help.runtime.build_revision != expected.build_revision
    {
        return Err(
            "installed MCP build or contract differs; install the matching release and reconnect"
                .into(),
        );
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct Status {
    server: Option<Server>,
    history: Option<Freshness>,
    uploads: Option<Uploads>,
    upload_error: Option<String>,
}

#[derive(Deserialize)]
struct Server {
    node: String,
    state: Connection,
    message: Option<String>,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Connection {
    Unchecked,
    Ready,
    Unavailable,
}

#[derive(Deserialize)]
struct Freshness {
    nodes: Vec<Member>,
    group_views: Option<Views>,
}

#[derive(Deserialize)]
struct Member {
    node_id: String,
    lexical_current: bool,
    views_current: bool,
    artifacts: Artifacts,
}

#[derive(Deserialize)]
struct Artifacts {
    metadata: Artifact,
    lexical: Artifact,
    dense: Artifact,
}

#[derive(Deserialize)]
struct Views {}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Artifact {
    Missing,
    Stale,
    Ready,
    Disabled,
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
struct Uploads {
    pending_commands: u64,
    pending_sources: u64,
}

impl Status {
    fn member(&self) -> Option<&Member> {
        let node = &self.server.as_ref()?.node;
        self.history
            .as_ref()?
            .nodes
            .iter()
            .find(|member| &member.node_id == node)
    }

    pub fn semantic(&self) -> bool {
        self.member()
            .is_some_and(|member| member.artifacts.dense == Artifact::Ready)
    }

    /// What a passed check established about the release named by `stamp`.
    #[must_use]
    pub fn summary(&self, stamp: &Stamp) -> String {
        let build = stamp
            .build_revision
            .get(..12)
            .unwrap_or(&stamp.build_revision);
        let search = if self.semantic() {
            "word and semantic"
        } else {
            "word"
        };
        format!("Build {build} installed; this machine's history current; {search} search ready")
    }
}

#[derive(Deserialize)]
struct Refresh {
    ready: bool,
    uploads: Option<Uploads>,
    upload_error: Option<String>,
    watcher: Option<Watcher>,
}
#[derive(Deserialize)]
struct Watcher {
    running: bool,
}

/// A running watcher can complete pending ingestion before the next check.
#[must_use]
pub fn refreshing(result: &CallToolResult) -> bool {
    decode::<Refresh>(result).is_ok_and(|status| {
        (!status.ready
            || status
                .uploads
                .is_some_and(|queue| queue.pending_commands > 0 || queue.pending_sources > 0))
            && status.upload_error.is_none()
            && status.watcher.is_some_and(|watcher| watcher.running)
    })
}

pub fn status(result: &CallToolResult) -> Result<Status, String> {
    let status: Status = decode(result)?;
    let server = status
        .server
        .as_ref()
        .ok_or("configure this machine's Mash service")?;
    if server.state != Connection::Ready || server.message.is_some() {
        return Err(
            "history service is not ready; inspect status and restore its connection".into(),
        );
    }
    let history = status
        .history
        .as_ref()
        .ok_or("service history status is missing")?;
    if history.group_views.is_none() {
        return Err("service search recipe is missing".into());
    }
    let member = status
        .member()
        .ok_or("this machine's service history is missing")?;
    if !member.lexical_current
        || member.artifacts.metadata != Artifact::Ready
        || member.artifacts.lexical != Artifact::Ready
        || !matches!(member.artifacts.dense, Artifact::Ready | Artifact::Disabled)
        || (status.semantic() && !member.views_current)
    {
        return Err("service search views are missing or stale; refresh explicitly before declaring them ready".into());
    }
    if status.upload_error.is_some()
        || status
            .uploads
            .as_ref()
            .is_some_and(|queue| queue.pending_commands > 0 || queue.pending_sources > 0)
    {
        return Err("this machine has pending history uploads; complete ingestion before declaring it ready".into());
    }
    Ok(status)
}

#[derive(Deserialize)]
struct SearchResult {
    shared_error: Option<String>,
    shared: bool,
}

pub fn search(result: &CallToolResult) -> Result<(), String> {
    let result: SearchResult = decode(result)?;
    if result.shared_error.is_some() || !result.shared {
        return Err("read-only smoke search could not verify the history service".into());
    }
    Ok(())
}

fn decode<T: serde::de::DeserializeOwned>(result: &CallToolResult) -> Result<T, String> {
    if result.is_error == Some(true) {
        return Err("Mash returned a tool error; inspect results".into());
    }
    serde_json::from_value(
        result
            .structured_content
            .clone()
            .ok_or("Mash check lacks structured content")?,
    )
    .map_err(|_| "Mash check returned an incompatible contract".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> serde_json::Value {
        json!({
            "ready": true,
            "server": {"node": "one", "state": "ready", "message": null},
            "history": {
                "group_views": {"build": {"embedding_text": "dialogue"}},
                "nodes": [{"node_id": "one", "lexical_current": true, "views_current": true,
                    "artifacts": {"metadata": "ready", "lexical": "ready", "dense": "ready"}}]
            },
            "uploads": {"pending_commands": 0, "pending_sources": 0},
            "runtime": {"build_revision": "revision", "contract_fingerprint": "current", "contract_matches": true}
        })
    }

    #[test]
    fn deployment_rejects_stale_contracts_and_nonready_successful_status() {
        let fixture = fixture();
        let expected = Stamp {
            contract_fingerprint: "current".into(),
            build_revision: "revision".into(),
        };
        assert!(help(&CallToolResult::structured(fixture.clone()), &expected).is_ok());
        for stamp in [
            Stamp {
                contract_fingerprint: "old".into(),
                build_revision: "revision".into(),
            },
            Stamp {
                contract_fingerprint: "current".into(),
                build_revision: "old".into(),
            },
        ] {
            assert!(help(&CallToolResult::structured(fixture.clone()), &stamp).is_err());
        }
        let current = status(&CallToolResult::structured(fixture.clone())).unwrap();
        assert!(current.semantic());
        assert_eq!(
            current.summary(&expected),
            "Build revision installed; this machine's history current; word and semantic search ready"
        );
        for (pointer, value) in [
            ("/server", serde_json::Value::Null),
            ("/server/state", json!("unavailable")),
            ("/server/message", json!("offline")),
            ("/server/node", json!("absent")),
            ("/history", serde_json::Value::Null),
            ("/history/group_views", serde_json::Value::Null),
            ("/history/nodes/0/lexical_current", json!(false)),
            ("/history/nodes/0/views_current", json!(false)),
            ("/history/nodes/0/artifacts", serde_json::Value::Null),
            ("/history/nodes/0/artifacts/metadata", json!("stale")),
            ("/history/nodes/0/artifacts/lexical", json!("missing")),
            ("/history/nodes/0/artifacts/dense", json!("stale")),
            ("/history/nodes/0/artifacts/dense", json!("future-state")),
            ("/uploads/pending_commands", json!(1)),
            ("/uploads/pending_sources", json!(1)),
        ] {
            let mut changed = fixture.clone();
            *changed.pointer_mut(pointer).unwrap() = value;
            assert!(
                status(&CallToolResult::structured(changed)).is_err(),
                "{pointer}"
            );
        }
        let mut changed = fixture.clone();
        changed["upload_error"] = json!("invalid upload queue");
        assert!(status(&CallToolResult::structured(changed)).is_err());
        let mut lexical = fixture;
        lexical["history"]["nodes"][0]["artifacts"]["dense"] = json!("disabled");
        lexical["history"]["nodes"][0]["views_current"] = json!(false);
        let current = status(&CallToolResult::structured(lexical)).unwrap();
        assert!(!current.semantic());
        assert_eq!(
            current.summary(&expected),
            "Build revision installed; this machine's history current; word search ready"
        );
    }

    #[test]
    fn deployment_checks_the_selected_machine_while_another_machine_is_stale() {
        let mut current = fixture();
        current["ready"] = json!(false);
        current["history"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "node_id": "other", "lexical_current": false, "views_current": false,
                "artifacts": {"metadata": "ready", "lexical": "stale", "dense": "stale"}
            }));
        assert!(status(&CallToolResult::structured(current.clone())).is_ok());
        current["server"]["node"] = json!("other");
        assert!(status(&CallToolResult::structured(current)).is_err());
    }

    #[test]
    fn smoke_search_requires_the_service_result() {
        assert!(search(&CallToolResult::structured(json!({"shared":true}))).is_ok());
        for value in [
            json!({"shared":false}),
            json!({"shared":true,"shared_error":"offline"}),
            json!({}),
        ] {
            assert!(search(&CallToolResult::structured(value)).is_err());
        }
    }

    #[test]
    fn only_a_node_with_a_running_watcher_is_worth_waiting_for() {
        let response = |ready: bool, watcher: serde_json::Value| {
            CallToolResult::structured(json!({"ready": ready, "watcher": watcher}))
        };
        let running = json!({"definition": "unit", "running": true});
        assert!(refreshing(&response(false, running.clone())));
        assert!(!refreshing(&response(true, running)));
        assert!(!refreshing(&response(false, json!({"running": false}))));
        assert!(!refreshing(&response(false, serde_json::Value::Null)));
        let mut pending = fixture();
        pending["uploads"]["pending_commands"] = json!(1);
        pending["watcher"] = json!({"running": true});
        assert!(refreshing(&CallToolResult::structured(pending.clone())));
        pending["upload_error"] = json!("invalid upload queue");
        assert!(!refreshing(&CallToolResult::structured(pending)));
    }
}
