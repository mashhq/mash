//! What identifies a project: a repository address, the same for every
//! machine, or a folder on one machine. Agents and Git spell one address
//! many ways, so everything that compares addresses compares these keys.
//!
//! There is no SQL twin of these functions: the service derives stored
//! memberships with them and derives again when [`RULES`] rises.

/// The version of the keys and of the rules that attach them. Raise it when
/// either changes, so the service derives stored memberships again.
pub const RULES: i32 = 1;

const MAX: usize = 2048;

/// The key of a repository address: `host/owner/name` in ASCII lowercase,
/// without scheme, user, port, query, trailing slash or `.git`. A bare
/// `owner/name` is GitHub's. None for a local path, a `file:` address or
/// anything that names no repository.
pub fn address(raw: &str) -> Option<String> {
    let text = raw.trim();
    if text.is_empty()
        || text.len() > MAX
        || text.chars().any(|c| c.is_whitespace() || c.is_control())
        || local(text)
    {
        return None;
    }
    let text = text.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = match text.split_once("://") {
        Some((scheme, rest)) => {
            if scheme.eq_ignore_ascii_case("file") || !scheme_like(scheme) {
                return None;
            }
            let (authority, path) = rest.split_once('/')?;
            (host(authority)?, path)
        }
        None => bare(text)?,
    };
    let path = path.trim_matches('/');
    let path = path
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    if path.is_empty() || path.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return None;
    }
    Some(format!("{host}/{path}").to_ascii_lowercase())
}

/// The key of a folder on one machine: an absolute path with forward
/// slashes and no trailing slash, lowercased when it is a Windows drive
/// path, which that system compares without case.
pub fn folder(raw: &str) -> Option<String> {
    let text = raw.trim_end_matches(['\r', '\n']);
    if text.is_empty() || text.len() > 4096 || text.contains('\0') || !local(text) {
        return None;
    }
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    let mut key = text.replace('\\', "/");
    while key.len() > 1 && key.ends_with('/') {
        key.pop();
    }
    if drive(&key) {
        key = key.to_lowercase();
        if key.len() == 2 {
            key.push('/');
        }
    }
    Some(key)
}

/// The repository's own name: the last part of an address key.
pub fn name(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

/// Where the repository lives: an address key without its name.
pub fn owner(key: &str) -> &str {
    key.rsplit_once('/').map_or("", |(owner, _)| owner)
}

/// The last part of a folder key, as a project's first name.
pub fn folder_name(key: &str) -> &str {
    key.trim_end_matches('/').rsplit('/').next().unwrap_or(key)
}

/// Whether a new address in a folder continues an earlier one: a transfer
/// keeps the name and a rename keeps the host and owner.
pub fn continues(earlier: &str, new: &str) -> bool {
    name(earlier) == name(new) || owner(earlier) == owner(new)
}

fn local(text: &str) -> bool {
    text.starts_with(['/', '\\', '~']) || drive(text)
}

fn drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes.get(2).is_none_or(|next| matches!(next, b'/' | b'\\'))
}

fn scheme_like(scheme: &str) -> bool {
    !scheme.is_empty()
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

/// A host without its user and port.
fn host(authority: &str) -> Option<&str> {
    let host = authority.rsplit('@').next()?;
    let host = match host.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name,
        _ => host,
    };
    (!host.is_empty() && !host.contains(':')).then_some(host)
}

/// An address without a scheme: `user@host:path`, `host/owner/name`, or
/// GitHub's `owner/name`.
fn bare(text: &str) -> Option<(&str, &str)> {
    let slash = text.find('/').unwrap_or(text.len());
    if let Some(colon) = text.find(':').filter(|colon| *colon < slash) {
        return Some((host(&text[..colon])?, &text[colon + 1..]));
    }
    let (first, rest) = text.split_once('/')?;
    if first.contains('.') {
        return Some((first, rest));
    }
    let path = rest.trim_end_matches('/');
    (!first.is_empty() && !first.contains('@') && !path.is_empty() && !path.contains('/'))
        .then_some(("github.com", text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spelling_of_one_address_has_one_key() {
        for raw in [
            "https://github.com/MashHQ/mash.git",
            "https://github.com/mashhq/mash",
            "https://github.com/mashhq/mash/",
            "http://github.com/mashhq/mash.git",
            "git@github.com:mashhq/mash.git",
            "git@github.com:/mashhq/mash",
            "ssh://git@github.com/mashhq/mash.git",
            "ssh://git@github.com:22/mashhq/mash.git",
            "git+ssh://git@github.com/mashhq/mash",
            "git://github.com/mashhq/mash.git",
            "https://token@GitHub.com/mashhq/mash.git?ref=main#readme",
            "github.com/mashhq/mash",
            "mashhq/mash",
            "  MashHQ/Mash.git\n",
        ] {
            assert_eq!(
                address(raw).as_deref(),
                Some("github.com/mashhq/mash"),
                "{raw}"
            );
        }
    }

    #[test]
    fn other_hosts_and_nested_groups_keep_their_whole_path() {
        assert_eq!(
            address("git@gitlab.example.com:Team/sub/tool.git").as_deref(),
            Some("gitlab.example.com/team/sub/tool")
        );
        assert_eq!(
            address("https://codeberg.org/someone/thing").as_deref(),
            Some("codeberg.org/someone/thing")
        );
        assert_ne!(address("kojah/mash"), address("mashhq/mash"));
    }

    #[test]
    fn paths_and_things_that_name_no_repository_have_no_address() {
        for raw in [
            "",
            " ",
            "/home/sam/atlas",
            "~/atlas",
            r"C:\Users\sam\atlas",
            "C:/Users/sam/atlas",
            "file:///home/sam/atlas",
            "atlas",
            "https://github.com/",
            "https://github.com",
            "a/b/c",
            "owner/../name",
            "two words/name",
            "git@:owner/name",
        ] {
            assert_eq!(address(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn folders_compare_as_the_hooks_compare_them() {
        assert_eq!(
            folder("/home/sam/atlas/").as_deref(),
            Some("/home/sam/atlas")
        );
        assert_eq!(folder("/").as_deref(), Some("/"));
        assert_eq!(
            folder(r"C:\Users\Sam\Atlas\").as_deref(),
            Some("c:/users/sam/atlas")
        );
        assert_eq!(folder(r"\\?\C:\Users\Sam").as_deref(), Some("c:/users/sam"));
        assert_eq!(folder("C:").as_deref(), Some("c:/"));
        assert_eq!(folder("/Home/Sam").as_deref(), Some("/Home/Sam"));
        assert_eq!(folder("relative/path"), None);
        assert_eq!(folder("https://github.com/a/b"), None);
        assert_eq!(folder(""), None);
    }

    #[test]
    fn a_transfer_or_a_rename_continues_an_address_and_a_stranger_does_not() {
        let old = "github.com/kojah/mash";
        assert!(continues(old, "github.com/mashhq/mash"));
        assert!(continues(old, "github.com/kojah/reflexx"));
        assert!(!continues(old, "github.com/someone/else"));
        assert_eq!(name(old), "mash");
        assert_eq!(owner(old), "github.com/kojah");
        assert_eq!(folder_name("/home/sam/atlas"), "atlas");
    }
}
