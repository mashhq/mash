//! A chat's topic phrases checked: none generic, none naming the subject
//! of another, and each cited first at the item whose words show it.

/// Whether a topic phrase names only a kind of work, a tool or filter used
/// along the way, a role or the chat itself, with no subject of its own.
pub(super) fn generic(phrase: &str) -> bool {
    const WORDS: &[&str] = &[
        "a",
        "agent",
        "agents",
        "and",
        "assistant",
        "bug",
        "bugs",
        "build",
        "builds",
        "change",
        "changes",
        "chat",
        "ci",
        "cleanup",
        "cli",
        "code",
        "codebase",
        "coding",
        "command",
        "commands",
        "debug",
        "debugging",
        "development",
        "docs",
        "documentation",
        "error",
        "errors",
        "failure",
        "failures",
        "feature",
        "features",
        "filter",
        "filters",
        "fix",
        "fixes",
        "fixing",
        "flag",
        "flags",
        "for",
        "general",
        "guidelines",
        "help",
        "implementation",
        "improvement",
        "improvements",
        "instructions",
        "issue",
        "issues",
        "maintenance",
        "misc",
        "new",
        "of",
        "project",
        "prompt",
        "refactor",
        "refactoring",
        "repo",
        "repository",
        "review",
        "role",
        "script",
        "scripts",
        "session",
        "setup",
        "software",
        "system",
        "task",
        "tasks",
        "test",
        "testing",
        "tests",
        "the",
        "tool",
        "tools",
        "update",
        "updates",
        "usage",
        "various",
        "work",
        "workflow",
    ];
    phrase
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .all(|word| WORDS.contains(&word.to_lowercase().as_str()))
}

/// The words of a phrase: three letters or more, lower case, without the
/// words that join others.
fn words(phrase: &str) -> Vec<String> {
    const JOINING: &[&str] = &["and", "for", "from", "the", "with"];
    phrase
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|word| word.chars().count() >= 3 && !JOINING.contains(&word.as_str()))
        .collect()
}

/// Whether `text` holds `word` or a form of it (`upload` in `uploads`).
fn holds(text: &str, word: &str) -> bool {
    let stem: String = word.chars().take(5).collect();
    text.split(|c: char| !c.is_alphanumeric())
        .any(|own| own.to_lowercase().starts_with(&stem))
}

/// Each phrase whose naming words all name another's too, with that
/// other's index: two phrases for one subject.
pub(super) fn repeated(phrases: &[String]) -> Vec<(usize, usize)> {
    let mut repeats = Vec::new();
    for (index, phrase) in phrases.iter().enumerate() {
        let own = words(phrase);
        if own.is_empty() {
            continue;
        }
        let other = phrases.iter().enumerate().find(|(at, other)| {
            *at != index
                && (words(other).len() > own.len()
                    || (*at < index && words(other).len() == own.len()))
                && own.iter().all(|word| holds(other, word))
        });
        if let Some((at, _)) = other {
            repeats.push((index, at));
        }
    }
    repeats
}

/// The problem with a phrase that repeats another's subject.
pub(super) fn repeat_problem((index, at): (usize, usize)) -> String {
    format!(
        "topics[{index}].phrase: it names the subject of topics[{at}]; give each subject one phrase."
    )
}

/// Put first among `sources` the item whose quote, else its statement,
/// holds most of the phrase's words, so the topic is cited where the chat
/// shows it; the order is kept among equals.
pub(super) fn clearest_first<'a>(
    phrase: &str,
    sources: &mut [String],
    item: impl Fn(&str) -> Option<(&'a str, &'a str)>,
) {
    let wanted = words(phrase);
    let score = |id: &str| {
        item(id).map_or((0, 0), |(quote, statement)| {
            let count = |text: &str| wanted.iter().filter(|word| holds(text, word)).count();
            (count(quote), count(statement))
        })
    };
    let Some(best) = (0..sources.len())
        .max_by(|a, b| score(&sources[*a]).cmp(&score(&sources[*b])).then(b.cmp(a)))
    else {
        return;
    };
    sources[..=best].rotate_right(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_topic_naming_only_a_kind_of_work_or_a_tool_is_generic() {
        assert!(generic("bug fixing"));
        assert!(generic("CLI tool usage"));
        assert!(!generic("search filters"));
        assert!(!generic("delta ingestion protocol"));
    }

    #[test]
    fn two_phrases_for_one_subject_are_named() {
        let phrases = [
            "upload retry tests".to_owned(),
            "flaky upload tests".to_owned(),
            "upload tests".to_owned(),
            "billing module".to_owned(),
        ];
        assert_eq!(repeated(&phrases), [(2, 0)]);
        assert!(repeat_problem((2, 0)).starts_with("topics[2]"));
        assert_eq!(repeated(&phrases[..2]), []);
        // Sharing a word is not naming one subject.
        let apart = [
            "fixture parser repair".to_owned(),
            "fixture documentation work".to_owned(),
        ];
        assert_eq!(repeated(&apart), []);
    }

    #[test]
    fn the_item_showing_the_subject_is_cited_first() {
        let items = [
            (
                "c1.s1",
                "Please work on it today.",
                "The person asked for help.",
            ),
            (
                "c1.s2",
                "the sidebar still overflowed",
                "The sidebar layout overflowed.",
            ),
            (
                "c2.s1",
                "Sidebar icons now collapse.",
                "The agent made the sidebar icons collapse.",
            ),
        ];
        let find = |id: &str| {
            items
                .iter()
                .find(|(own, ..)| *own == id)
                .map(|(_, quote, statement)| (*quote, *statement))
        };
        let mut sources: Vec<String> = ["c1.s1", "c1.s2", "c2.s1"].map(str::to_owned).to_vec();
        clearest_first("dashboard sidebar icons", &mut sources, find);
        assert_eq!(sources, ["c2.s1", "c1.s1", "c1.s2"]);
        let mut unchanged: Vec<String> = ["c1.s1", "c1.s2"].map(str::to_owned).to_vec();
        clearest_first("billing module", &mut unchanged, find);
        assert_eq!(unchanged, ["c1.s1", "c1.s2"]);
    }
}
