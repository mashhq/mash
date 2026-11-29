//! JSON with comments, as `OpenCode`'s config allows: `//` and `/* */`
//! comments and a comma before a closing bracket. Strings are left alone.

/// `text` as plain JSON: comments become spaces and a trailing comma is
/// dropped. Text that is not JSONC comes out as something a JSON parser
/// still refuses.
pub(super) fn to_json(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    // Where the last comma outside a string is, until a value follows it.
    let mut comma = None;
    while let Some(character) = characters.next() {
        match character {
            '"' => {
                comma = None;
                output.push(character);
                while let Some(inner) = characters.next() {
                    output.push(inner);
                    match inner {
                        '\\' => output.extend(characters.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '/' if characters.peek() == Some(&'/') => {
                for skipped in characters.by_ref() {
                    if skipped == '\n' {
                        output.push('\n');
                        break;
                    }
                }
            }
            '/' if characters.peek() == Some(&'*') => {
                characters.next();
                let mut star = false;
                for skipped in characters.by_ref() {
                    if star && skipped == '/' {
                        break;
                    }
                    star = skipped == '*';
                }
                output.push(' ');
            }
            ',' => {
                comma = Some(output.len());
                output.push(character);
            }
            '}' | ']' => {
                if let Some(index) = comma.take() {
                    output.replace_range(index..=index, " ");
                }
                output.push(character);
            }
            _ => {
                if !character.is_whitespace() {
                    comma = None;
                }
                output.push(character);
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::to_json;

    #[test]
    fn jsonc_comments_and_trailing_commas_are_removed_outside_strings() {
        let text = r#"{
  // a line comment with "quotes" and a brace }
  "$schema": "https://opencode.ai/config.json", /* block
  comment, */
  "mcp": {
    "mash": { "type": "local", "command": ["/bin/mash", "mcp",], },
  },
  "note": "kept // not a comment, /* nor this */ and \"a quote\",}",
}"#;
        let value: serde_json::Value = serde_json::from_str(&to_json(text)).unwrap();
        assert_eq!(value["mcp"]["mash"]["command"][1], "mcp");
        assert_eq!(
            value["note"],
            "kept // not a comment, /* nor this */ and \"a quote\",}"
        );
        // Plain JSON is unchanged, and broken text stays broken.
        assert_eq!(to_json(r#"{"a":[1,2]}"#), r#"{"a":[1,2]}"#);
        assert!(serde_json::from_str::<serde_json::Value>(&to_json("{\"a\": /* open")).is_err());
        assert!(
            serde_json::from_str::<serde_json::Value>(&to_json("{,}")).is_ok_and(
                |value: serde_json::Value| value.as_object().is_some_and(serde_json::Map::is_empty)
            )
        );
    }
}
