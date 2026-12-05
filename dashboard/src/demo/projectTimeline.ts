import type { ProjectTimeline } from "../lib/projectTimeline";

interface DemoUnit {
  readonly ref: { readonly source_id: string; readonly chat_id: string };
  readonly timestamps: readonly number[];
}
interface DemoTopic {
  readonly id: string;
  readonly signature: string;
  readonly label: string;
}

/** Illustrative phase bands over the demo's made-up conversations. */
export function projectTimelineFixture(
  units: readonly DemoUnit[],
  topics: readonly DemoTopic[],
  runId: string,
): ProjectTimeline {
  const days = [
    ...new Set(
      units.flatMap((unit) =>
        unit.timestamps.map((time) => new Date(time).toISOString().slice(0, 10)),
      ),
    ),
  ].sort();
  const after = (date: string) =>
    new Date(Date.parse(date) + 86_400_000).toISOString().slice(0, 10);
  const activity = days.map((period) => {
    const members = units.filter((unit) =>
      unit.timestamps.some((time) => new Date(time).toISOString().slice(0, 10) === period),
    );
    return {
      period,
      end: after(period),
      unit_count: members.length,
      chat_count: new Set(members.map((member) => `${member.ref.source_id}:${member.ref.chat_id}`))
        .size,
    };
  });
  const phases = topics.slice(0, 5).flatMap((topic, index) => {
    const first = days[Math.floor((index * days.length) / 7)];
    const last = days[Math.min(days.length - 1, Math.floor(((index + 2) * days.length) / 7))];
    if (!first || !last) return [];
    const end = after(last);
    const bins = activity.filter((bin) => bin.period >= first && bin.period < end);
    return [
      {
        id: `phase-${topic.id}-${first}`,
        topic_id: topic.id,
        topic_label: topic.label,
        signature: topic.signature,
        label: topic.label,
        start: first,
        end,
        unit_indices: units.flatMap((unit, i) =>
          unit.timestamps.some((time) => time >= Date.parse(first) && time < Date.parse(end))
            ? [i]
            : [],
        ),
        activity: bins.map((bin) => ({
          period: bin.period,
          end: bin.end,
          unit_count: bin.unit_count,
          support: bin.unit_count * 0.5,
          share: 0.5,
        })),
      },
    ];
  });
  const recurrence = phases[0];
  const restart = days[days.length - 3];
  const last = days.at(-1);
  if (recurrence && restart && last && restart >= recurrence.end) {
    const end = after(last);
    phases.push({
      ...recurrence,
      id: `${recurrence.id}-return`,
      start: restart,
      end,
      unit_indices: units.flatMap((unit, i) =>
        unit.timestamps.some((time) => time >= Date.parse(restart)) ? [i] : [],
      ),
      activity: activity
        .filter((bin) => bin.period >= restart)
        .map((bin) => ({
          period: bin.period,
          end: bin.end,
          unit_count: bin.unit_count,
          support: bin.unit_count * 0.5,
          share: 0.5,
        })),
    });
  }
  const markers = phases.slice(1, 4).flatMap((phase, index) => {
    const previous = phases[index];
    return previous && previous.start !== phase.start
      ? [
          {
            kind: "focus_change" as const,
            period: phase.start,
            from_topic_id: previous.topic_id,
            to_topic_id: phase.topic_id,
            unit_indices: phase.unit_indices.slice(0, 3),
          },
        ]
      : [];
  });
  return {
    kind: "project_timeline",
    format_version: 1,
    run_id: runId,
    interval: "day",
    min_share: 0.15,
    min_units: 1,
    phases,
    activity,
    markers,
    gaps: [],
    coverage: {
      analysed_units: units.length,
      dated_units: units.length,
      undated_units: 0,
      unknown_time_messages: 0,
      start: days[0] ?? null,
      end: last ? after(last) : null,
      sampled: false,
    },
    warnings: [],
  };
}
