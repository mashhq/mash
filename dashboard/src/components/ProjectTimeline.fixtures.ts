import type { ThemeResult } from "../lib/themes";
import { projectTimelineResult, required } from "../stories/fixtures";

/** Synthetic recurring workstreams with a distinct source for each phase. */
export function recurringTimeline(
  count: number,
  options: {
    daysBetween?: number;
    focusChanges?: boolean;
    topicCount?: number;
    topicsPerPeriod?: number;
  } = {},
): ThemeResult {
  const timeline = required(projectTimelineResult.phases ?? undefined, "timeline");
  const templates = timeline.phases.slice(0, 5);
  const topics = Array.from({ length: options.topicCount ?? templates.length }, (_, index) => {
    const topic = required(templates[index % templates.length], "topic");
    return options.topicCount
      ? {
          ...topic,
          topic_id: `synthetic-topic-${index}`,
          topic_label: `Workstream ${index + 1}`,
          signature: `synthetic-signature-${index}`,
        }
      : topic;
  });
  const first = Date.parse("2026-01-01");
  const topicsPerPeriod = options.topicsPerPeriod ?? templates.length;
  const phases = Array.from({ length: count }, (_, index) => {
    const topic = required(topics[index % topics.length], "topic");
    const time =
      first + Math.floor(index / topicsPerPeriod) * (options.daysBetween ?? 2) * 86_400_000;
    const start = new Date(time).toISOString().slice(0, 10);
    const end = new Date(time + 86_400_000).toISOString().slice(0, 10);
    return {
      ...topic,
      id: `recurring-${index}`,
      start,
      end,
      unit_indices: [index],
      activity: [{ period: start, end, unit_count: 1, support: 0.8, share: 0.8 }],
    };
  });
  const member = required(projectTimelineResult.timelineUnits?.[0], "source unit");
  return {
    ...projectTimelineResult,
    coverage: {
      ...projectTimelineResult.coverage,
      selected_units: count,
      eligible_units: count,
      attempted_units: count,
      analysed_units: count,
      selected_messages: count,
      sampled: false,
    },
    summaries: options.topicCount
      ? topics.map((topic) => ({
          ...required(projectTimelineResult.summaries[0], "summary"),
          id: topic.topic_id,
          label: topic.topic_label,
          signature: topic.signature,
        }))
      : projectTimelineResult.summaries,
    timelineUnits: phases.map((phase, index) => ({
      ...member,
      ref: { ...member.ref, chat_id: `recurring-chat-${index}` },
      first_message_id: `recurring-message-${index}`,
      title: `Recurring phase source ${index}`,
      timestamps: [Date.parse(phase.start) + 5000],
    })),
    phases: {
      ...timeline,
      phases,
      markers: options.focusChanges
        ? phases
            .filter((_, index) => index % topicsPerPeriod === 0)
            .map((phase) => ({
              kind: "focus_change" as const,
              period: phase.start,
              from_topic_id: required(topics[1], "prior topic").topic_id,
              to_topic_id: phase.topic_id,
              unit_indices: phase.unit_indices,
            }))
        : [],
      gaps: [],
      activity: phases
        .filter((_, index) => index % topicsPerPeriod === 0)
        .map((phase) => ({
          period: phase.start,
          end: phase.end,
          unit_count: topicsPerPeriod,
          chat_count: topicsPerPeriod,
        })),
      coverage: {
        ...timeline.coverage,
        start: "2026-01-01",
        end: phases.at(-1)?.end ?? "2026-01-02",
        analysed_units: count,
        dated_units: count,
      },
    },
  };
}
