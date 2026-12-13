import { isAgent } from "./api";
import type { BuilderRequest } from "./insightBuilder";
import type { InsightFilters } from "./insightQueries";
import { addDays, dayStart } from "./zoneDays";

export const usageQuestions = [
  {
    id: "usage",
    label: "Prompting",
    description: "User messages with dialogue, by the day they were recorded.",
  },
  {
    id: "models",
    label: "Models",
    description:
      "Assistant dialogue messages by recorded model. Unknown model includes messages without a model identifier.",
  },
  {
    id: "responses",
    label: "Response length",
    description:
      "Mean dialogue characters per assistant response. Responses without dialogue are excluded.",
  },
  {
    id: "turns",
    label: "Turn duration",
    description:
      "Seconds between a turn’s recorded first and last timestamps, for turns active in this period. Missing or reversed timestamps are excluded from durations.",
  },
  {
    id: "sessions",
    label: "Sessions",
    description:
      "Minutes from first to last event, split after gaps over 30 minutes. Sessions are clipped to the selected period. Single events have zero duration.",
  },
  {
    id: "tools",
    label: "Slow tools",
    description:
      "Mean and 95th percentile milliseconds by project and tool. Missing and ambiguous measurements are excluded from durations.",
  },
] as const;

export type UsageQuestion = (typeof usageQuestions)[number]["id"];
export const usageEvidenceLimit = 100;

/** The instant a day of the period begins in the home time zone. */
function dateBound(value: string, timeZone: string): number {
  const timestamp = dayStart(value, timeZone);
  if (!Number.isFinite(timestamp)) throw new Error("Choose a valid date for the usage period.");
  return timestamp;
}

/**
 * The period runs from midnight on its first day to midnight after its last,
 * both in the home time zone, so its ends agree with the days the service
 * buckets in that zone.
 */
function scope(
  filters: InsightFilters,
  timeZone: string,
): Pick<BuilderRequest, "selection" | "nodes"> {
  const start = filters.since ? dateBound(filters.since, timeZone) : undefined;
  const last = filters.until ? dateBound(filters.until, timeZone) : undefined;
  const end = last === undefined ? undefined : dateBound(addDays(filters.until, 1), timeZone);
  if (start !== undefined && end !== undefined && start >= end)
    throw new Error("The usage period must end on or after its first day.");
  if (filters.agent && !isAgent(filters.agent)) throw new Error("Choose an available agent.");
  return {
    ...(filters.machine ? { nodes: [filters.machine] } : {}),
    selection: {
      ...(start === undefined ? {} : { start }),
      ...(end === undefined ? {} : { end }),
      ...(filters.project ? { projects: [filters.project] } : {}),
      ...(isAgent(filters.agent)
        ? { agents: [filters.agent.startsWith("custom:") ? "custom" : filters.agent] }
        : {}),
      ...(filters.agent.startsWith("custom:") ? { exporters: [filters.agent.slice(7)] } : {}),
    },
  };
}

/** Prompts by day: the service buckets the days in the home time zone. */
function prompts(timeZone: string): BuilderRequest {
  return {
    version: 1,
    measures: [{ name: "prompts" }],
    group_by: [
      { kind: "time", field: "created_at", bucket: "day", timezone: timeZone, alias: "day" },
      "agent",
      "machine",
    ],
    order_by: [{ field: "day" }, { field: "agent" }, { field: "machine" }],
  };
}

const queries: Record<Exclude<UsageQuestion, "usage">, BuilderRequest> = {
  models: {
    version: 1,
    measures: [{ name: "model_messages", alias: "messages" }],
    group_by: ["model", "agent", "missing_model"],
    select: ["model", "agent", "messages", "missing_model"],
    order_by: [
      { field: "messages", direction: "desc" },
      { field: "model" },
      { field: "agent" },
      { field: "missing_model" },
    ],
  },
  responses: {
    version: 1,
    measures: [
      { name: "responses" },
      { name: "response_characters_mean", alias: "mean_characters" },
    ],
    group_by: ["agent"],
    order_by: [{ field: "mean_characters", direction: "desc" }, { field: "agent" }],
  },
  turns: {
    version: 1,
    measures: [
      { name: "turns" },
      { name: "timed_turns" },
      { name: "turn_duration_mean_seconds", alias: "mean_seconds" },
      { name: "turn_duration_p95_seconds", alias: "p95_seconds" },
    ],
    group_by: ["agent"],
    order_by: [{ field: "mean_seconds", direction: "desc" }, { field: "agent" }],
  },
  sessions: {
    version: 1,
    measures: [{ name: "sessions" }],
    session: { idle_minutes: 30 },
    group_by: [
      {
        kind: "duration",
        field: "elapsed_minutes",
        boundaries: [0, 5, 15, 30, 60, 120, 240],
        alias: "bin",
      },
      "agent",
    ],
    order_by: [{ field: "bin_start" }, { field: "agent" }],
  },
  tools: {
    version: 1,
    measures: [
      { name: "tool_calls", alias: "calls" },
      { name: "measured_tool_calls", alias: "measured_calls" },
      { name: "tool_duration_mean_ms", alias: "mean_ms" },
      { name: "tool_duration_p95_ms", alias: "p95_ms" },
    ],
    group_by: ["project", "tool_name"],
    order_by: [
      { field: "mean_ms", direction: "desc" },
      { field: "project" },
      { field: "tool_name" },
    ],
  },
};

function definition(question: UsageQuestion, timeZone: string): BuilderRequest {
  return question === "usage" ? prompts(timeZone) : queries[question];
}

/** A usage question over a period of days in the home time zone. */
export function usageQuery(
  question: UsageQuestion,
  filters: InsightFilters,
  timeZone: string,
): BuilderRequest {
  return { ...definition(question, timeZone), ...scope(filters, timeZone) };
}

const evidenceMeasures: Record<UsageQuestion, string> = {
  usage: "prompts",
  models: "messages",
  responses: "responses",
  turns: "mean_seconds",
  sessions: "sessions",
  tools: "mean_ms",
};

export function usageEvidenceQuery(
  question: UsageQuestion,
  filters: InsightFilters,
  timeZone: string,
): BuilderRequest {
  const query = definition(question, timeZone);
  const alias = evidenceMeasures[question];
  return {
    version: 1,
    ...scope(filters, timeZone),
    measures: query.measures.filter((measure) => (measure.alias ?? measure.name) === alias),
    ...(query.session ? { session: query.session } : {}),
    evidence: { limit: usageEvidenceLimit, measures: [alias] },
  };
}
