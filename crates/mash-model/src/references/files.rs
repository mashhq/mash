use super::Chat;

pub(super) fn relative(raw: &str) -> Option<String> {
    let path = raw.replace('\\', "/");
    if path.len() > 2048
        || path.contains(char::is_control)
        || path.contains(':')
        || path.starts_with(['/', '~'])
    {
        return None;
    }
    let parts: Vec<_> = path
        .split('/')
        .filter(|p| !matches!(*p, "" | "."))
        .collect();
    if parts.is_empty() || parts.contains(&"..") {
        return None;
    }
    Some(parts.join("/"))
}

/// No filesystem access: these are paths on the machine that recorded the chat.
pub(super) fn path(chat: &Chat<'_>, raw: &str, cwd: Option<&str>) -> Option<String> {
    let project = chat.folder.and_then(crate::project::folder)?;
    let main = chat.main_folder.and_then(crate::project::folder);
    // A subfolder of the main checkout has a known root. A separate worktree
    // uses its own recorded folder; both share the recorded repository key.
    let root = main
        .as_deref()
        .filter(|m| project.starts_with(&format!("{m}/")))
        .unwrap_or(&project);
    let absolute = if let Some(path) = crate::project::folder(raw) {
        path
    } else {
        let cwd = cwd.and_then(crate::project::folder);
        let cwd = cwd.as_deref().unwrap_or(&project);
        format!("{cwd}/{}", relative(raw)?)
    };
    let suffix = absolute.strip_prefix(&format!("{root}/")).or_else(|| {
        main.as_ref()
            .and_then(|main| absolute.strip_prefix(&format!("{main}/")))
    })?;
    relative(suffix)
}
