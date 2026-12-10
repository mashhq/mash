use super::config::{Configuration, Kind, Manager};
use super::model::{Action, Diagnostic, Machine, Service, State, compatibility, now};
use crate::core::Paths;
use futures_util::{StreamExt, stream};

pub(super) fn local_files(paths: &Paths) -> (Vec<Service>, Vec<String>) {
    let mut services = Vec::new();
    let inventory = crate::runtime::inspect(paths);
    let queue = crate::config::load(paths.config.as_deref())
        .ok()
        .and_then(|config| {
            config
                .path
                .parent()
                .map(|directory| directory.join("ingestion"))
        });
    let (watch_state, watch_summary) = match queue.as_deref().map(crate::watch::active).transpose()
    {
        Ok(Some(true)) => (State::Healthy, "Watcher running"),
        Ok(Some(false)) => (State::Stopped, "Not running"),
        Ok(None) | Err(_) => (State::Unknown, "Could not check watcher status"),
    };
    services.push(Service { id:"watcher-leadership".into(), name:"Automatic indexing".into(), kind:Kind::Watcher,
        state:watch_state, summary:watch_summary.into(), checked_at:now(), pid:None, actions:vec![],
        control_note:"Configure a managed watcher service to enable controls here.".into(),
        diagnostics:vec![Diagnostic {label:"What this checks".into(),value:"Checks watcher leadership for this machine. Upload status reports whether history has reached the server.".into()}],
        compatibility:None, control_revision: None, logs_available:false });
    let mut warnings = vec![
        "Process inventory covers registered MCP and watcher processes for this configuration."
            .into(),
    ];
    if !inventory.complete {
        warnings.push("Some runtime records could not be inspected.".into());
    }
    for process in inventory.processes {
        let kind = match process.kind {
            crate::runtime::Kind::Mcp => Kind::Mcp,
            crate::runtime::Kind::IndexWatch => Kind::Watcher,
        };
        let compatibility = compatibility(&process.build_revision);
        let superseded = process.state != crate::runtime::State::Current;
        let state = match compatibility.state {
            State::Healthy if superseded => State::Degraded,
            other => other,
        };
        let summary = match state {
            State::Failed => "Running · incompatible build",
            State::Unknown => "Running · build unknown",
            State::Degraded if kind == Kind::Mcp => {
                "Running · older build; reconnect Mash in the agent to update"
            }
            State::Degraded => "Running · older build; restart it to update",
            _ => "Running · current build",
        };
        services.push(Service {
            id: format!("runtime-{}", process.pid),
            name: format!("{} · PID {}", if kind == Kind::Mcp { "Mash MCP" } else { "Index watcher" }, process.pid),
            kind, state, summary: summary.into(), checked_at: now(), pid: Some(process.pid), actions: vec![],
            control_note: if kind == Kind::Mcp {
                "The agent owns this stdio process. Reconnect Mash from that agent to use an upgraded binary."
            } else {
                "This is a live runtime observation, not a supervisor target. Manage it through its configured service entry or the terminal that started it."
            }.into(),
            diagnostics: vec![], compatibility: Some(compatibility), control_revision: None, logs_available: false,
        });
    }
    (services, warnings)
}

pub(super) async fn local(config: Option<&Configuration>, paths: &Paths) -> Machine {
    let owned_paths = paths.clone();
    let (mut services, mut warnings) =
        tokio::task::spawn_blocking(move || local_files(&owned_paths))
            .await
            .unwrap_or_else(|_| (vec![], vec!["Local status worker failed.".into()]));
    services.push(Service {
        id: "dashboard".into(), name: "Dashboard".into(), kind: Kind::Dashboard,
        state: State::Healthy, summary: "Running · serving this request".into(), checked_at: now(),
        pid: Some(std::process::id()), actions: vec![],
        control_note: "This process serves the current page. Use an external supervisor to stop or restart it.".into(),
        diagnostics: vec![Diagnostic { label: "Build".into(), value: crate::build_revision().into() }],
        compatibility: None, control_revision: None, logs_available: false,
    });
    let mut running: Vec<String> = vec![];
    if let Some(config) = config {
        running = stream::iter(config.services.clone())
            .map(managed)
            .buffered(4)
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .filter_map(|(service, running)| {
                let id = running.then(|| service.id.clone());
                services.push(service);
                id
            })
            .collect();
    } else {
        warnings.push("Service management and remote machines are not configured.".into());
    }
    let owned_paths = paths.clone();
    match tokio::task::spawn_blocking(move || crate::config::load(owned_paths.config.as_deref()))
        .await
    {
        Ok(Ok(configuration)) => services.extend(endpoints(&configuration).await),
        _ => warnings.push("Could not load the Mash server connection.".into()),
    }
    fold_health(&mut services, &running);
    Machine {
        id: config.map_or("local", |config| config.node.as_str()).into(),
        platform: std::env::consts::OS.into(),
        checked_at: now(),
        reachable: true,
        services,
        warnings,
    }
}

/// Show one row for a supervised process and the health check of the same
/// thing. The supervisor only knows the process is running; the check says
/// whether it works. Both observations stay in the row's diagnostics.
///
/// Only an unambiguous pair is joined: one supervised service of that kind.
/// A stopped process whose check still passes keeps both rows, because
/// something else is then answering.
fn fold_health(services: &mut Vec<Service>, running: &[String]) {
    for (kind, check, ready) in [
        (Kind::Server, "server", "Running · ready"),
        (Kind::Qdrant, "qdrant", "Running · ready"),
        (
            Kind::Watcher,
            "watcher-leadership",
            "Running · watching agent histories",
        ),
    ] {
        let supervised: Vec<usize> = services
            .iter()
            .enumerate()
            .filter(|(_, service)| service.kind == kind && service.id.starts_with("managed-"))
            .map(|(index, _)| index)
            .collect();
        let (&[process], Some(at)) = (
            supervised.as_slice(),
            services.iter().position(|service| service.id == check),
        ) else {
            continue;
        };
        let up = running.contains(&services[process].id);
        if !up && services[at].state == State::Healthy {
            continue;
        }
        let health = services.remove(at);
        let process = &mut services[process - usize::from(at < process)];
        if up && health.state == State::Healthy {
            process.state = State::Healthy;
            process.summary = ready.into();
        } else if up {
            process.state = State::Degraded;
            process.summary = if kind == Kind::Watcher {
                "Process running · not holding this index yet".into()
            } else {
                format!("Process running · {}", health.summary)
            };
        }
        process.diagnostics.push(Diagnostic {
            label: health.name,
            value: health.summary,
        });
        process.diagnostics.extend(health.diagnostics);
    }
}

async fn managed(configured: super::config::Service) -> (Service, bool) {
    let (state, detail) = match super::manager::status(&configured).await {
        Ok(value) => value,
        Err(message) => (State::Unknown, message),
    };
    let actions = if configured.allow_control
        && configured.kind != Kind::Dashboard
        && super::manager::supported(configured.manager)
        && state != State::Unknown
    {
        match state {
            State::Stopped | State::Failed => vec![Action::Start],
            _ if configured.manager == Manager::WindowsTask => vec![Action::Stop],
            _ => vec![Action::Stop, Action::Restart],
        }
    } else {
        vec![]
    };
    let service = Service {
        id: format!("managed-{}", configured.id),
        name: configured.name.clone(),
        kind: configured.kind,
        state: if state == State::Healthy {
            State::Degraded
        } else {
            state
        },
        summary: match state {
            State::Healthy => "Process running · application health not established",
            State::Stopped => "Stopped",
            State::Failed => "Supervisor reports failure",
            _ => "Unknown",
        }
        .into(),
        checked_at: now(),
        pid: None,
        actions,
        control_note: if configured.allow_control {
            "Only explicitly configured supervisor actions are permitted."
        } else {
            "Management is disabled for this service in configuration."
        }
        .into(),
        diagnostics: vec![Diagnostic {
            label: "Supervisor report".into(),
            value: detail,
        }],
        compatibility: None,
        control_revision: Some(configured.control_revision()),
        logs_available: configured.log.is_some()
            || matches!(
                configured.manager,
                Manager::SystemdUser | Manager::SystemdSystem
            ),
    };
    (service, state == State::Healthy)
}

async fn endpoints(configuration: &crate::config::ResolvedConfig) -> Vec<Service> {
    let Ok(client) = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(5))
        .build()
    else {
        return vec![];
    };
    let mut checks = Vec::new();
    if let Some(shared) = &configuration.shared {
        let mut request = mash_app::shared::client::window::stamp(client.get(format!(
            "{}/v1/freshness",
            shared.api_url.trim_end_matches('/')
        )))
        .header("x-mash-group", &shared.group_id)
        .header("x-mash-node", &shared.node_id);
        if let Some(token) = shared.token() {
            request = request.bearer_auth(token);
        }
        checks.push((
            "server".to_owned(),
            "Mash server endpoint".to_owned(),
            Kind::Server,
            request,
        ));
    }
    stream::iter(checks).map(|(id, name, kind, request)| async move {
        let (state, summary) = match request.send().await {
            Ok(response) if response.status().is_success() => (State::Healthy, "Readiness endpoint responded successfully".to_owned()),
            Ok(response) => (State::Degraded, format!("Endpoint responded HTTP {}; readiness not established", response.status().as_u16())),
            Err(_) => (State::Unknown, "Endpoint unreachable; this does not prove its process is stopped".into()),
        };
        Service { id, name, kind, state, summary, checked_at:now(), pid:None,
            actions:vec![], control_note:"Endpoint health is separate from supervisor state. Configure the owning process on its machine to manage it.".into(),
            diagnostics:vec![Diagnostic { label:"Scope".into(), value:"This check does not certify every collection, historical record or client runtime schema.".into() }],
            compatibility:None, control_revision: None, logs_available:false }
    }).buffered(2).collect().await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, kind: Kind, state: State, summary: &str) -> Service {
        Service {
            id: id.into(),
            name: id.into(),
            kind,
            state,
            summary: summary.into(),
            checked_at: 0,
            pid: None,
            actions: vec![],
            control_note: String::new(),
            diagnostics: vec![],
            compatibility: None,
            control_revision: None,
            logs_available: false,
        }
    }

    #[test]
    fn services_probe_joins_a_running_process_with_its_health_check() {
        let supervised = |id| row(id, Kind::Server, State::Degraded, "Process running");
        let check = |state| row("server", Kind::Server, state, "Endpoint said so");
        let running = ["managed-api".to_owned()];

        // A running process whose check passes is one healthy row.
        let mut services = vec![check(State::Healthy), supervised("managed-api")];
        fold_health(&mut services, &running);
        assert_eq!(services.len(), 1);
        assert_eq!(services[0].id, "managed-api");
        assert_eq!(services[0].state, State::Healthy);
        assert_eq!(services[0].summary, "Running · ready");
        assert_eq!(services[0].diagnostics[0].value, "Endpoint said so");

        // A running process whose check fails still needs attention.
        let mut services = vec![supervised("managed-api"), check(State::Unknown)];
        fold_health(&mut services, &running);
        assert_eq!(services.len(), 1);
        assert_eq!(services[0].state, State::Degraded);
        assert_eq!(services[0].summary, "Process running · Endpoint said so");

        // A stopped process and its failing check are one fact.
        let stopped = || row("managed-api", Kind::Server, State::Stopped, "Stopped");
        let mut services = vec![stopped(), check(State::Unknown)];
        fold_health(&mut services, &[]);
        assert_eq!(services.len(), 1);
        assert_eq!(services[0].state, State::Stopped);
        assert_eq!(services[0].summary, "Stopped");

        // A stopped process whose check passes means something else answers,
        // and two supervised servers cannot both own one check: keep every row.
        let mut services = vec![stopped(), check(State::Healthy)];
        fold_health(&mut services, &[]);
        assert_eq!(services.len(), 2);
        let mut services = vec![
            supervised("managed-api"),
            supervised("managed-other"),
            check(State::Healthy),
        ];
        fold_health(&mut services, &running);
        assert_eq!(services.len(), 3);
    }
}
