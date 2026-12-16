use super::{Advice, AggregateOp, Catalog, Grain, MeasureDefinition, TimeBucket, fields};

pub fn catalog() -> Catalog {
    Catalog {
        version: 1,
        grains: vec![Grain::Chats, Grain::Messages, Grain::Turns, Grain::ToolCalls, Grain::Sessions, Grain::Annotations, Grain::AnnotationFacts, Grain::ChatTopics, Grain::ChatSubjects],
        fields: fields::definitions(),
        measures: definitions(),
        aggregate_ops: vec![AggregateOp::Count, AggregateOp::CountDistinct, AggregateOp::Sum, AggregateOp::Mean, AggregateOp::Min, AggregateOp::Max, AggregateOp::Percentile],
        filter_ops: ["eq", "ne", "lt", "lte", "gt", "gte", "in", "not_in", "is_null", "is_not_null", "contains", "and", "or", "not"].into_iter().map(str::to_owned).collect(),
        time_buckets: vec![TimeBucket::Day, TimeBucket::Week, TimeBucket::Month],
        advice: vec![Advice { code: "selection_semantics".into(), message: "Time selection uses inclusive start and exclusive end. Turns use selected-message membership and tool calls use selected endpoint membership. Source revision and excluded undated-message coverage accompany execution results.".into() }, Advice { code: "missing_values".into(), message: "A comparison never matches a row whose field is missing (NULL): ne, not_in and not leave those rows out, as lt, lte, gt, gte and contains do. Combine with is_null under or to keep them.".into() }, Advice { code: "limit".into(), message: "limit keeps the first rows in the requested order. When more rows matched, the result's advice carries limit_reached; truncated reports only the max_rows and max_bytes safety caps.".into() }],
        examples: super::examples::examples(),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "the flat measure catalogue keeps each measure's grain, unit and coverage meaning together"
)]
pub(super) fn definitions() -> Vec<MeasureDefinition> {
    use Grain::{
        AnnotationFacts, Annotations, ChatSubjects, ChatTopics, Messages, Sessions, ToolCalls,
        Turns,
    };
    let definitions = [
        (
            "prompts",
            Messages,
            "prompts",
            "Dated user messages containing dialogue that the person wrote.",
            "Undated messages are excluded. User messages the agent or another program wrote count in automated_messages instead.",
        ),
        (
            "automated_messages",
            Messages,
            "messages",
            "Dated user messages containing dialogue that the agent or another program wrote: hook and command output, task notifications, other sessions' messages, SDK and scheduled prompts.",
            "Undated messages are excluded. History indexed before message origins were recorded counts as prompts until it is indexed again.",
        ),
        (
            "responses",
            Messages,
            "messages",
            "Assistant messages containing dialogue.",
            "Undated messages remain when selection has no time bounds.",
        ),
        (
            "model_messages",
            Messages,
            "messages",
            "Assistant dialogue messages grouped by recorded model when requested.",
            "Use model and missing_model dimensions to retain unknown-model coverage.",
        ),
        (
            "response_characters_mean",
            Messages,
            "characters",
            "Mean stored dialogue character count per assistant dialogue message.",
            "Missing character counts are excluded by the average.",
        ),
        (
            "turns",
            Turns,
            "turns",
            "All selected turns.",
            "Includes turns with missing or invalid timestamps.",
        ),
        (
            "timed_turns",
            Turns,
            "turns",
            "Turns with both timestamps and a nonnegative recorded span.",
            "Untimed and invalid turns are excluded.",
        ),
        (
            "turn_duration_mean_seconds",
            Turns,
            "seconds",
            "Mean valid recorded turn span, including possible idle gaps.",
            "Untimed and invalid turns are excluded. Include turns and timed_turns for coverage.",
        ),
        (
            "turn_duration_p95_seconds",
            Turns,
            "seconds",
            "Exact continuous 95th percentile of valid recorded turn spans.",
            "Untimed and invalid turns are excluded.",
        ),
        (
            "sessions",
            Sessions,
            "sessions",
            "Inactivity sessions, including single-event zero-duration sessions. At the default 30-minute idle time they are stored with each chat and belong to the period their start falls in.",
            "Undated messages cannot form a session. Another idle time computes sessions from the selected messages, clipped to the window.",
        ),
        (
            "session_duration_mean_minutes",
            Sessions,
            "minutes",
            "Mean inactivity-session elapsed duration.",
            "Includes zero-duration sessions.",
        ),
        (
            "session_duration_p95_minutes",
            Sessions,
            "minutes",
            "Exact continuous 95th percentile of session duration.",
            "Includes zero-duration sessions.",
        ),
        (
            "active_minutes",
            Sessions,
            "minutes",
            "Active time: the sum of sessions' first-to-last-message spans.",
            "Undated messages are excluded; single-message sessions add nothing.",
        ),
        (
            "busy_minutes",
            Sessions,
            "minutes",
            "Busy time: time within sessions when a tool call was running, overlapping calls of a chat merged.",
            "Tool calls with no start or duration are excluded. Stored sessions only: null at another idle time. Calls in different chats at once each count.",
        ),
        (
            "tool_calls",
            ToolCalls,
            "calls",
            "All selected tool activities.",
            "Includes derived, missing and ambiguous durations.",
        ),
        (
            "measured_tool_calls",
            ToolCalls,
            "calls",
            "Tool activities with measured, unambiguous duration.",
            "Derived, missing and ambiguous durations are excluded.",
        ),
        (
            "tool_duration_mean_ms",
            ToolCalls,
            "milliseconds",
            "Mean measured, unambiguous tool duration.",
            "Include tool_calls and measured_tool_calls for measurement coverage.",
        ),
        (
            "shell_runs",
            ToolCalls,
            "calls",
            "Shell calls, named or unclassified; group by program for what they ran.",
            "Tools other than a shell are excluded.",
        ),
        (
            "failed_runs",
            ToolCalls,
            "calls",
            "Shell calls whose result recorded a nonzero exit status.",
            "Calls whose result records no exit status (Claude Code's) are excluded; compare with shell_runs grouped by exit_status for coverage.",
        ),
        (
            "tool_duration_p95_ms",
            ToolCalls,
            "milliseconds",
            "Exact continuous 95th percentile of measured, unambiguous tool duration.",
            "Derived, missing and ambiguous durations are excluded.",
        ),
        (
            "annotated_chats",
            Annotations,
            "chats",
            "Chats whose latest annotation is current: written for the chat as it is now. The person's correction is the latest for the content it corrected. Group by outcome or goal for outcome and goal counts, or by source for how many the person corrected.",
            "Only chats the person had annotated count. Count latest annotations by state (current, stale, failed, excluded) for coverage; selected chats with none are missing. A chat whose notes the person marked wrong is excluded, by the person (source person).",
        ),
        (
            "friction_moments",
            AnnotationFacts,
            "moments",
            "Friction moments named by chats' latest current annotations, each citing a message.",
            "Chats not annotated, or whose annotation is stale, failed or excluded, contribute none; report annotated_chats beside it.",
        ),
        (
            "choices_made",
            AnnotationFacts,
            "choices",
            "Design, technology and process choices the person made or confirmed, from chats' latest current annotations, each citing the person's message. Group by value (the kind) and subject.",
            "Chats not annotated, or whose annotation is stale, failed or excluded, contribute none; report annotated_chats beside it.",
        ),
        (
            "topic_chats",
            ChatTopics,
            "chats",
            "Chats under a topic: group by topic (with topic_id, since names need not be unique) and filter topic_level, or topic_top for the broadest topics, so each chat counts once per topic at one level.",
            "Only chats whose annotation names topic phrases placed in a topic count; phrases wait for the next annotation run to be placed. Read coverage topic_hierarchy for how many are.",
        ),
        (
            "subject_chats",
            ChatSubjects,
            "chats",
            "Chats whose choices name a subject, however they spelled it: group by subject (with subject_id) for what the person's choices are about most.",
            "Only chats whose annotation names choices merged into a subject count; new spellings wait for the next annotation run. Read coverage subjects for how many are.",
        ),
    ];
    definitions
        .into_iter()
        .map(
            |(name, grain, unit, description, missing_data)| MeasureDefinition {
                name: name.into(),
                grain,
                unit: unit.into(),
                description: description.into(),
                missing_data: missing_data.into(),
            },
        )
        .collect()
}
