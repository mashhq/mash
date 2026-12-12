use super::*;

fn words(text: &str) -> Vec<Vec<Option<String>>> {
    parse(text)
        .unwrap()
        .into_iter()
        .filter_map(|item| match item {
            Item::Command(simple) => Some(simple.words),
            Item::Close(_) => None,
        })
        .collect()
}

fn lit(words: &[&str]) -> Vec<Option<String>> {
    words.iter().map(|w| Some((*w).to_owned())).collect()
}

#[test]
fn lists_quotes_and_assignments() {
    assert_eq!(
        words("cd /work/atlas && GIT_EDITOR=true git commit -m 'a; b' || echo \"x\\\"y\""),
        vec![
            lit(&["cd", "/work/atlas"]),
            lit(&["git", "commit", "-m", "a; b"]),
            lit(&["echo", "x\"y"]),
        ]
    );
}

#[test]
fn here_documents_and_substitutions_are_skipped_not_read() {
    let text = "git commit -q -F - <<'EOF'\nSubject; with ) and && inside\n\nbody\nEOF\ngit log --oneline -1";
    assert_eq!(
        words(text),
        vec![
            lit(&["git", "commit", "-q", "-F", "-"]),
            lit(&["git", "log", "--oneline", "-1"]),
        ]
    );
    let text = "git commit -m \"$(cat <<'EOF'\nFix (the) thing\n\nMore )\nEOF\n)\" && git status";
    let parsed = words(text);
    assert_eq!(parsed[0][..2], lit(&["git", "commit"])[..]);
    assert_eq!(parsed[0][3], None);
    assert_eq!(parsed[1], lit(&["git", "status"]));
}

#[test]
fn redirections_subshells_and_comments() {
    let parsed = parse("(cd /a && git commit -m x) 2>&1 | tail -1 # note").unwrap();
    assert_eq!(
        parsed,
        vec![
            Item::Command(Simple {
                words: lit(&["cd", "/a"]),
                depth: 1,
                joined: false,
            }),
            Item::Command(Simple {
                words: lit(&["git", "commit", "-m", "x"]),
                depth: 1,
                joined: true,
            }),
            Item::Close(1),
            Item::Command(Simple {
                words: lit(&["tail", "-1"]),
                depth: 0,
                joined: false,
            }),
        ]
    );
}

#[test]
fn control_flow_and_unbalanced_text_are_unreadable() {
    for text in [
        "for d in a b; do git commit; done",
        "if true; then git commit; fi",
        "{ git commit; }",
        "echo 'open",
        "cat <<EOF\nno end",
        "f() { git commit; }",
    ] {
        assert_eq!(parse(text), None, "{text}");
    }
}

#[test]
fn wrapped_shells_unwrap_once() {
    let parsed = words("/bin/bash -lc \"git commit -m 'done'\"");
    assert_eq!(unwrap(&parsed[0]), Some("git commit -m 'done'"));
    assert_eq!(unwrap(&lit(&["python3", "-c", "x"])), None);
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(512))]
    #[test]
    fn any_text_is_read_or_refused_without_panicking(text in "[ -~\\n\\t→é#'\"$`(){}<>&|;\\\\]{0,200}") {
        let _ = parse(&text);
    }
}
