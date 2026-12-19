//! Service readiness, history freshness and client upload state.
use super::{Status, json, line, safe, warning};

pub(super) fn coverage(
    out: &mut String,
    value: &crate::core::coverage::Report,
) -> Result<(), serde_json::Error> {
    line(out, "\nScoped coverage (retained data and recorded scans):");
    json(out, "  Requested scope", &value.scope)?;
    line(out, &format!("  Absence proven: {}", value.absence_proven));
    json(out, "  Limitations", &value.limitations)?;
    json(out, "  Unavailable nodes", &value.unavailable_nodes)?;
    for member in &value.members {
        line(out, &format!("  Node: {}", safe(&member.node_id)));
        match &member.retained {
            Some(rows) => json(out, "    Retained rows (message bounds in Unix ms)", rows)?,
            None => line(out, "    Scoped retained rows: unknown/unreported"),
        }
        if let Some(certificate) = &member.source_coverage {
            json(out, "    Source coverage", certificate)?;
        }
        match &member.providers {
            Some(scans) => {
                for scan in scans {
                    line(
                        out,
                        &format!(
                            "    Provider: {} · configured={} · rejected_sources={}",
                            scan.provider, scan.configured, scan.rejected_sources
                        ),
                    );
                    json(
                        out,
                        "      Recorded scan state (not historical completeness)",
                        &scan.state,
                    )?;
                }
            }
            None => line(out, "    Provider scan coverage: unknown/unreported"),
        }
    }
    Ok(())
}

pub(super) fn status(out: &mut String, value: &Status<'_>) -> Result<(), serde_json::Error> {
    line(out, &format!("Mash status — search ready: {}", value.ready));
    match value.server {
        Some(server) => {
            line(out, &format!("Mash server: {}", safe(&server.url)));
            json(out, "Connection", &server.state)?;
            if let Some(service) = &server.service {
                line(out, &service_line(service));
            }
            warning(out, "connection", server.message.as_deref());
        }
        None => warning(
            out,
            "connection",
            Some("configure a Mash server with `mash init`"),
        ),
    }
    agents(out, &serde_json::to_value(value.installation)?);
    if let Some(watcher) = value.watcher {
        json(out, "Automatic indexing", watcher)?;
    }
    if !value.connectors.is_empty() {
        json(out, "History connectors", &value.connectors)?;
    }
    if let Some(uploads) = value.uploads {
        json(out, "Uploads", uploads)?;
    }
    warning(out, "uploads", value.upload_error);
    if let Some(history) = &value.history {
        freshness(out, history)?;
    }
    for reread in value.rereads {
        warning(out, "history needs reading again", Some(&reread.summary));
    }
    if let Some(memory) = value.memory {
        line(out, &memory_line(memory));
    }
    warning(out, "memory", value.memory_error);
    if let Some(background) = value.background_annotation {
        line(out, &background.line());
    }
    if let Some(report) = value.coverage {
        coverage(out, report)?;
    }
    Ok(())
}

pub(super) fn freshness(
    out: &mut String,
    shared: &crate::shared::FreshnessSummary<'_>,
) -> Result<(), serde_json::Error> {
    line(out, &format!("History group: {}", safe(shared.group_id)));
    if let Some(unpublished) = shared.unpublished_nodes {
        json(out, "Machines awaiting history", &unpublished)?;
    }
    for node in &shared.nodes {
        line(
            out,
            &format!(
                "  Node {} · revision={} · {} chats, {} messages · lexical_current={} · views_current={}",
                safe(node.node_id),
                node.revision,
                node.chats,
                node.messages,
                node.lexical_current,
                node.views_current
            ),
        );
        json(out, "    Last synced", &node.last_synced_at)?;
        json(out, "    Last updated", &node.last_updated_at)?;
        if let Some(artifacts) = node.artifacts {
            json(out, "    Artifacts", artifacts)?;
        }
        if let Some(coverage) = node.source_coverage {
            json(out, "    Source coverage", coverage)?;
        }
    }
    Ok(())
}

/// Saved memory for the project, and its session-start index against the
/// budget.
fn memory_line(memory: &crate::core::inspection::ProjectMemory) -> String {
    use super::super::memory::scope;
    use super::safe;
    let omitted = match memory.index_omitted {
        0 => String::new(),
        omitted => format!(" · {omitted} not listed: use recall_records"),
    };
    // The project by its name, with where this checkout says it is.
    let place = match &memory.project {
        Some(project) => format!("{} ({})", safe(&project.name), scope(&memory.scope)),
        None => scope(&memory.scope),
    };
    let also = if memory.also.is_empty() {
        String::new()
    } else {
        let addresses: Vec<String> = memory.also.iter().map(|address| safe(address)).collect();
        format!(" · also saved under {}", addresses.join(", "))
    };
    format!(
        "Memory for {place}: {} in force · {} to review · session index {} of {} bytes{omitted}{also}",
        memory.records, memory.needs_review, memory.index_bytes, memory.index_budget
    )
}

/// One line per connected agent, and what would repair the first that needs
/// it; `mash status --installation` has the findings.
fn agents(out: &mut String, installation: &serde_json::Value) {
    let clients = installation["clients"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let described = clients
        .iter()
        .map(|client| {
            let agent = client["agent"].as_str().unwrap_or("agent");
            let connection = client["connection"].as_str().unwrap_or("unknown");
            match client["attention"].as_u64().unwrap_or(0) {
                0 => format!("{agent} ({connection})"),
                attention => format!("{agent} ({connection}, {attention} to fix)"),
            }
        })
        .collect::<Vec<_>>();
    if !described.is_empty() {
        line(out, &format!("Agents: {}", safe(&described.join(" · "))));
    }
    warning(out, "agents", installation["next_action"].as_str());
}

/// The service's release and protocol window beside this machine's.
fn service_line(service: &mash_model::service_protocol::Service) -> String {
    use crate::shared::client::window::VERSION;
    use mash_model::service_protocol::{Compatibility, PROTOCOL};
    let release = service
        .version
        .as_deref()
        .map_or_else(String::new, |version| format!("Mash {version}, "));
    let verdict = match service.compatibility {
        Compatibility::Compatible => "inside its window",
        Compatibility::UpgradeService => "newer than the service: upgrade the service first",
        Compatibility::UpgradeClient => "outside its window: upgrade this machine",
    };
    format!(
        "Service: {release}protocol {} (serves machines at protocol {} to {}); this machine: Mash {VERSION}, protocol {PROTOCOL}, {verdict}",
        service.protocol, service.oldest_protocol, service.protocol
    )
}

#[cfg(test)]
mod tests {
    use mash_model::service_protocol::{PROTOCOL, Service};

    #[test]
    fn status_names_the_service_release_and_whether_this_machine_is_inside_its_window() {
        let inside = super::service_line(&Service::observed(
            Some("9.0.0".into()),
            PROTOCOL + 1,
            PROTOCOL,
        ));
        assert!(inside.starts_with(&format!("Service: Mash 9.0.0, protocol {}", PROTOCOL + 1)));
        assert!(inside.ends_with("inside its window"), "{inside}");
        let older = super::service_line(&Service::observed(None, PROTOCOL - 1, 0));
        assert!(older.ends_with("upgrade the service first"), "{older}");
    }
}
