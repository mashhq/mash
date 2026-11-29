use super::*;

const COMMAND: [&str; 2] = ["/opt/mash/bin/mash", "mcp"];

/// A hand-kept file: other servers, a key Mash knows nothing about, and
/// formatting of its own.
const KEPT: &str = r#"{
  "$schema": "https://example.test/mcp.schema.json",
  "mcpServers": {
    "zeta": { "command": "npx", "args": ["-y", "zeta"], "env": { "TOKEN": "${env:ZETA}" } },
    "alpha": {
      "url": "https://example.test/mcp",
      "headers": { "X-Number": 1e3 }
    }
  },
  "experimental": { "flags": [true, null, 1.50] }
}
"#;

#[derive(serde::Deserialize)]
struct File {
    #[serde(rename = "mcpServers")]
    servers: std::collections::BTreeMap<String, Server>,
}

#[derive(serde::Deserialize)]
struct Server {
    r#type: Option<String>,
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
}

fn mash(text: &str) -> Server {
    let mut file: File = serde_json::from_str(text).unwrap();
    file.servers.remove("mash").unwrap()
}

#[test]
fn cursor_mcp_file_is_created_with_only_the_mash_server() {
    let text = with_server(None, &COMMAND).unwrap();
    assert_eq!(
        text,
        r#"{
  "mcpServers": {
    "mash": {
      "type": "stdio",
      "command": "/opt/mash/bin/mash",
      "args": [
        "mcp"
      ]
    }
  }
}
"#
    );
    // An empty object, and one whose servers were all removed, gain it too.
    for empty in ["{}", "{\"mcpServers\": {}}", " {\n}\n"] {
        assert_eq!(with_server(Some(empty), &COMMAND).unwrap(), text, "{empty}");
    }
}

#[test]
fn cursor_mcp_merge_keeps_every_other_member_as_it_was_written() {
    let text = with_server(Some(KEPT), &COMMAND).unwrap();
    // Each other server and unknown key is there byte for byte, in the
    // order it was written, with Mash's entry after the servers it found.
    for kept in [
        r#""$schema": "https://example.test/mcp.schema.json""#,
        r#""zeta": { "command": "npx", "args": ["-y", "zeta"], "env": { "TOKEN": "${env:ZETA}" } }"#,
        "\"alpha\": {\n      \"url\": \"https://example.test/mcp\",\n      \"headers\": { \"X-Number\": 1e3 }\n    }",
        r#""experimental": { "flags": [true, null, 1.50] }"#,
    ] {
        assert!(text.contains(kept), "{kept}\n{text}");
    }
    let order: Vec<usize> = ["$schema", "zeta", "alpha", "\"mash\"", "experimental"]
        .iter()
        .map(|key| text.find(key).unwrap())
        .collect();
    assert!(order.is_sorted(), "{text}");
    let server = mash(&text);
    assert_eq!(server.r#type.as_deref(), Some("stdio"));
    assert_eq!(server.command.as_deref(), Some(COMMAND[0]));
    assert_eq!(server.args, ["mcp"]);

    // Writing again changes nothing, and removing gives back a file with
    // the same members as the original.
    assert_eq!(with_server(Some(&text), &COMMAND).unwrap(), text);
    let removed = without_server(&text).unwrap().unwrap();
    assert!(!removed.contains("mash"), "{removed}");
    let (before, after): (serde_json::Value, serde_json::Value) = (
        serde_json::from_str(KEPT).unwrap(),
        serde_json::from_str(&removed).unwrap(),
    );
    assert_eq!(before, after);
    assert_eq!(without_server(&removed), Ok(None));
}

#[test]
fn cursor_mcp_merge_replaces_a_stale_entry_where_it_was() {
    let stale = r#"{"mcpServers": {"first": {"command": "a"}, "mash": {"command": "/old/mash", "args": ["mcp"], "env": {"X": "1"}}, "last": {"command": "b"}}}"#;
    let text = with_server(Some(stale), &["/new/mash", "--config", "/c.toml", "mcp"]).unwrap();
    assert!(
        !text.contains("/old/mash") && !text.contains("\"env\""),
        "{text}"
    );
    let server = mash(&text);
    assert_eq!(server.command.as_deref(), Some("/new/mash"));
    assert_eq!(server.args, ["--config", "/c.toml", "mcp"]);
    let order: Vec<usize> = ["first", "\"mash\"", "last"]
        .iter()
        .map(|key| text.find(key).unwrap())
        .collect();
    assert!(order.is_sorted(), "{text}");
    // A key written twice is left with one entry.
    let twice = r#"{"mcpServers": {"mash": {"command": "/a"}, "mash": {"command": "/b"}}}"#;
    let text = with_server(Some(twice), &COMMAND).unwrap();
    assert_eq!(text.matches("\"mash\"").count(), 1, "{text}");
    // Removing the only server leaves an empty object, not a missing key.
    let removed = without_server(&text).unwrap().unwrap();
    assert_eq!(removed, "{\n  \"mcpServers\": {}\n}\n");
}

#[test]
fn cursor_mcp_file_that_is_not_what_cursor_writes_is_refused() {
    for malformed in [
        "",
        "{",
        "[]",
        "\"text\"",
        "{\"mcpServers\": []}",
        "{\"mcpServers\": {\"mash\": {\"command\": \"/x\"},}}",
        "{\"mcpServers\": {}} trailing",
        "// a comment\n{}",
    ] {
        assert_eq!(with_server(Some(malformed), &COMMAND), None, "{malformed}");
        assert_eq!(without_server(malformed), Err(()), "{malformed}");
    }
}

#[test]
fn cursor_mcp_file_on_disk_is_replaced_whole_or_left_untouched() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join(".cursor").join("mcp.json");
    let command: Vec<OsString> = COMMAND.iter().map(OsString::from).collect();
    // Nothing to remove before there is a file; registering creates it and
    // its folder.
    assert_eq!(unregister(&path), Ok(false));
    assert!(!path.exists());
    register(&path, &command).unwrap();
    assert_eq!(mash(&std::fs::read_to_string(&path).unwrap()).args, ["mcp"]);
    assert_eq!(unregister(&path), Ok(true));
    assert_eq!(unregister(&path), Ok(false));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "{\n  \"mcpServers\": {}\n}\n"
    );

    // A file someone is in the middle of editing is named and not written.
    let broken = "{\"mcpServers\": {\"theirs\": {\"command\": \"x\"}";
    std::fs::write(&path, broken).unwrap();
    for message in [
        register(&path, &command).unwrap_err(),
        unregister(&path).unwrap_err(),
    ] {
        assert!(message.contains("mcp.json"), "{message}");
        assert!(message.contains("left it as it is"), "{message}");
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
    // No partial file is left beside it either way.
    let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["mcp.json"]);
}

#[cfg(unix)]
#[test]
fn cursor_mcp_file_is_private_and_a_link_to_it_stays_a_link() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let real = home.path().join("dotfiles").join("mcp.json");
    std::fs::create_dir_all(real.parent().unwrap()).unwrap();
    std::fs::write(&real, KEPT).unwrap();
    let path = home.path().join(".cursor").join("mcp.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&real, &path).unwrap();
    let command: Vec<OsString> = COMMAND.iter().map(OsString::from).collect();
    register(&path, &command).unwrap();
    assert!(std::fs::symlink_metadata(&path).unwrap().is_symlink());
    let text = std::fs::read_to_string(&real).unwrap();
    assert!(
        text.contains("\"zeta\"") && text.contains(COMMAND[0]),
        "{text}"
    );
    let mode = std::fs::metadata(&real).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}
