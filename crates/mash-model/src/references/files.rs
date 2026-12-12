use super::{Chat, checkouts::Checkouts};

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

/// An absolute folder key for a path, relative ones against `cwd`. `..`
/// steps back lexically, as a shell's logical `cd` does; `~` stays unknown.
pub(super) fn absolute(raw: &str, cwd: Option<&str>) -> Option<String> {
    let joined = if let Some(path) = crate::project::folder(raw) {
        path
    } else {
        let cwd = crate::project::folder(cwd?)?;
        format!("{}/{}", cwd.trim_end_matches('/'), raw.replace('\\', "/"))
    };
    if joined.starts_with('~') || joined.contains(char::is_control) {
        return None;
    }
    let at = joined.find('/')?;
    let (prefix, rest) = joined.split_at(at);
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    crate::project::folder(&format!("{prefix}/{}", parts.join("/")))
}

/// No filesystem access: these are paths on the machine that recorded the
/// chat, placed in a checkout that machine's chats recorded.
pub(super) fn resolve<'c>(
    checkouts: &'c Checkouts,
    chat: &Chat<'_>,
    raw: &str,
    cwd: Option<&str>,
) -> Option<(&'c str, String)> {
    let raw = raw.trim();
    // An absolute path that steps back is not taken apart.
    if crate::project::folder(raw).is_some() && raw.split(['/', '\\']).any(|part| part == "..") {
        return None;
    }
    checkouts.locate(&absolute(raw, cwd.or(chat.folder))?)
}

#[cfg(test)]
pub(super) fn path(chat: &Chat<'_>, raw: &str, cwd: Option<&str>) -> Option<String> {
    resolve(&Checkouts::new(chat), chat, raw, cwd).map(|(_, path)| path)
}
