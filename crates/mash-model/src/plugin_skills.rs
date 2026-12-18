//! Skill sources used by the bundled plugin and Mashy's suggestions.
macro_rules! file {
    ($path:literal) => {
        (
            $path,
            include_str!(concat!("../../../plugins/mash/", $path)),
        )
    };
}

/// Files relative to the Mash plugin root, checked against that tree by the
/// plugin-bundle tests.
pub const FILES: &[(&str, &str)] = &[
    file!("skills/analyze/SKILL.md"),
    file!("skills/brief/SKILL.md"),
    file!("skills/check/SKILL.md"),
    file!("skills/dashboard/SKILL.md"),
    file!("skills/export/SKILL.md"),
    file!("skills/forget/SKILL.md"),
    file!("skills/handoff/SKILL.md"),
    file!("skills/history/SKILL.md"),
    file!("skills/results/SKILL.md"),
    file!("skills/resume/SKILL.md"),
    file!("skills/review-memory/SKILL.md"),
    file!("skills/save-memory/SKILL.md"),
    file!("skills/setup/SKILL.md"),
    file!("skills/show-memory/SKILL.md"),
    file!("skills/standup/SKILL.md"),
    file!("skills/status/SKILL.md"),
    file!("skills/troubleshoot/SKILL.md"),
];

/// The plugin's commands and the first sentence of each description.
pub fn descriptions() -> impl Iterator<Item = (String, String)> {
    FILES.iter().filter_map(|(path, text)| {
        let name = path.strip_prefix("skills/")?.strip_suffix("/SKILL.md")?;
        let description = text
            .lines()
            .find_map(|line| line.strip_prefix("description:"))
            .unwrap_or_default()
            .trim();
        let sentence = description
            .split_once(". ")
            .map_or(description, |(first, _)| first);
        Some((
            format!("/mash:{name}"),
            sentence.chars().take(200).collect(),
        ))
    })
}
