import { list, object, text } from "./insights";
import type { ThemePresentation } from "./themeControls";
import { dayOf } from "./zoneDays";

interface PhaseActivity {
  readonly period: string;
  readonly end: string;
  readonly unit_count: number;
  readonly support: number;
  readonly share: number;
}
interface TimelineActivity {
  readonly period: string;
  readonly end: string;
  readonly unit_count: number;
  readonly chat_count: number;
}
export interface ProjectPhase {
  readonly id: string;
  readonly topic_id: string;
  readonly topic_label: string;
  readonly signature: string;
  readonly label: string;
  readonly start: string;
  readonly end: string;
  readonly unit_indices: readonly number[];
  readonly activity: readonly PhaseActivity[];
}
export interface FocusChange {
  readonly kind: "focus_change";
  readonly period: string;
  readonly from_topic_id: string;
  readonly to_topic_id: string;
  readonly unit_indices: readonly number[];
}
export interface ProjectTimeline {
  readonly kind: "project_timeline";
  readonly format_version: 1;
  readonly run_id: string;
  readonly interval: "day" | "week" | "month";
  readonly min_share: number;
  readonly min_units: number;
  readonly phases: readonly ProjectPhase[];
  readonly markers: readonly FocusChange[];
  readonly activity: readonly TimelineActivity[];
  readonly gaps: readonly {
    readonly start: string;
    readonly end: string;
    readonly label: string;
  }[];
  readonly coverage: {
    readonly analysed_units: number;
    readonly dated_units: number;
    readonly undated_units: number;
    readonly unknown_time_messages: number;
    readonly start: string | null;
    readonly end: string | null;
    readonly sampled: boolean;
  };
  readonly warnings: readonly string[];
}
function amount(value: unknown, integer = false): number {
  if (
    typeof value !== "number" ||
    !Number.isFinite(value) ||
    value < 0 ||
    (integer && !Number.isSafeInteger(value))
  )
    throw new Error("Mash returned an invalid timeline count.");
  return value;
}
function date(value: unknown): string {
  const result = text(value);
  if (
    !/^\d{4}-\d{2}-\d{2}$/.test(result) ||
    !Number.isFinite(Date.parse(result)) ||
    new Date(result).toISOString().slice(0, 10) !== result
  )
    throw new Error("Mash returned an invalid timeline date.");
  return result;
}
function range(row: Record<string, unknown>, start = "start"): { start: string; end: string } {
  const first = date(row[start]);
  const end = date(row.end);
  if (first >= end) throw new Error("Mash returned an invalid timeline range.");
  return { start: first, end };
}
function activity(value: unknown): PhaseActivity {
  const row = object(value);
  const span = range(row, "period");
  const share = amount(row.share);
  if (share > 1) throw new Error("Mash returned an invalid timeline share.");
  return {
    period: span.start,
    end: span.end,
    unit_count: amount(row.unit_count, true),
    support: amount(row.support),
    share,
  };
}
export function parseProjectTimeline(
  value: unknown,
  unitCount: number,
  topics: readonly string[],
): ProjectTimeline | null {
  if (value == null) return null;
  const row = object(value);
  if (row.kind !== "project_timeline" || row.format_version !== 1)
    throw new Error("This project timeline needs a newer dashboard.");
  if (row.interval !== "day" && row.interval !== "week" && row.interval !== "month")
    throw new Error("Mash returned an invalid timeline interval.");
  const refs = (value: unknown) =>
    list(value).map((value) => {
      const index = amount(value, true);
      if (index >= unitCount) throw new Error("Mash returned an unknown timeline source.");
      return index;
    });
  const topic = (value: unknown) => {
    const id = text(value);
    if (!topics.includes(id)) throw new Error("Mash returned an unknown timeline theme.");
    return id;
  };
  const coverage = object(row.coverage);
  if (typeof coverage.sampled !== "boolean")
    throw new Error("Mash returned invalid timeline coverage.");
  const phases = list(row.phases).map((value): ProjectPhase => {
    const phase = object(value);
    return {
      ...range(phase),
      id: text(phase.id),
      topic_id: topic(phase.topic_id),
      topic_label: text(phase.topic_label),
      signature: text(phase.signature),
      label: text(phase.label),
      unit_indices: refs(phase.unit_indices),
      activity: list(phase.activity).map(activity),
    };
  });
  if (new Set(phases.map((phase) => phase.id)).size !== phases.length)
    throw new Error("Mash returned duplicate timeline phases.");
  return {
    kind: "project_timeline",
    format_version: 1,
    run_id: text(row.run_id),
    interval: row.interval,
    min_share: amount(row.min_share),
    min_units: amount(row.min_units, true),
    phases,
    activity: list(row.activity).map((value) => {
      const bin = object(value);
      const span = range(bin, "period");
      return {
        period: span.start,
        end: span.end,
        unit_count: amount(bin.unit_count, true),
        chat_count: amount(bin.chat_count, true),
      };
    }),
    markers: list(row.markers).map((value) => {
      const marker = object(value);
      if (marker.kind !== "focus_change")
        throw new Error("Mash returned an unsupported timeline marker.");
      return {
        kind: "focus_change",
        period: date(marker.period),
        from_topic_id: topic(marker.from_topic_id),
        to_topic_id: topic(marker.to_topic_id),
        unit_indices: refs(marker.unit_indices),
      };
    }),
    gaps: list(row.gaps).map((value) => {
      const gap = object(value);
      return { ...range(gap), label: text(gap.label) };
    }),
    coverage: {
      analysed_units: amount(coverage.analysed_units, true),
      dated_units: amount(coverage.dated_units, true),
      undated_units: amount(coverage.undated_units, true),
      unknown_time_messages: amount(coverage.unknown_time_messages, true),
      start: coverage.start == null ? null : date(coverage.start),
      end: coverage.end == null ? null : date(coverage.end),
      sampled: coverage.sampled,
    },
    warnings: list(row.warnings).map(text),
  };
}
export function phaseLabel(phase: ProjectPhase, presentation: ThemePresentation): string {
  return (
    presentation.labels.find((label) => label.signature === phase.id)?.label ??
    presentation.labels.find((label) => label.signature === phase.signature)?.label ??
    phase.topic_label
  );
}
// A timeline's phases, bins, gaps and markers are the calendar days, weeks
// and months the analysis put dialogue in, counted in the zone its request
// names (the home zone; UTC for requests from before zones). Their dates are
// "YYYY-MM-DD" labels in that zone, so they are formatted as written (read as
// UTC midnights) and labelled with the request's zone, never shifted again.
const dateFormatter = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  timeZone: "UTC",
});
const yearFormatter = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  year: "numeric",
  timeZone: "UTC",
});
export function timelineCrossesYears(start: number, end: number): boolean {
  return new Date(start).getUTCFullYear() !== new Date(end - 1).getUTCFullYear();
}
export function timelineDate(value: string, withYear = false): string {
  return (withYear ? yearFormatter : dateFormatter).format(new Date(value));
}
/**
 * The day a unit was observed on, as a label's UTC midnight like the
 * timeline's own dates. Its timestamps are instants that begin days in
 * `timeZone`, the zone the analysis counted in.
 */
export function timelineEvidenceTime(
  instants: readonly number[],
  phase: ProjectPhase | null,
  marker: FocusChange | null,
  timeZone: string,
): number | null {
  const timestamps = instants.map((instant) => Date.parse(dayOf(instant, timeZone)));
  if (!phase && marker) {
    const period = Date.parse(marker.period);
    return (
      [...timestamps].sort((a, b) => Math.abs(a - period) - Math.abs(b - period) || a - b)[0] ??
      null
    );
  }
  const observed = phase
    ? timestamps.filter((time) => time >= Date.parse(phase.start) && time < Date.parse(phase.end))
    : timestamps;
  return observed.length ? Math.min(...observed) : null;
}
export function timelineRange(start: string, end: string, withYear = false): string {
  const years = withYear || timelineCrossesYears(Date.parse(start), Date.parse(end));
  return `${timelineDate(start, years)} – ${timelineDate(new Date(Date.parse(end) - 1).toISOString(), years)}`;
}
