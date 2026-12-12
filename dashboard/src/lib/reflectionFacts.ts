// The reflection's facts: the numbers and shares Mash counts itself. They
// come with the reflection's context; without the Insights runtime the same
// facts that need only SQL are counted from one measures request instead.
import { projectLabel } from "./browse";
import { type BuilderRequest, runBuilder } from "./insightBuilder";
import type { InsightResult } from "./insights";
import type { ReflectionContext, Share } from "./reflection";
import type { Period } from "./reflectionPeriod";

export interface Facts {
  readonly busiestWeekday: string | null;
  readonly peakHour: number | null;
  readonly daysActive: number;
  readonly daysInPeriod: number;
  readonly prompts: number;
  readonly repositories: readonly Share[];
  readonly agents: readonly Share[];
  readonly machines: readonly Share[];
}

export function contextFacts(context: ReflectionContext): Facts {
  const { numbers } = context;
  return {
    busiestWeekday: numbers.busiest_weekday ?? null,
    peakHour: numbers.peak_hour ?? null,
    daysActive: numbers.days_active,
    daysInPeriod: numbers.days_in_period,
    prompts: numbers.prompts,
    repositories: context.repositories.map(({ name, share }) => ({ name, share })),
    agents: context.agents.map(({ agent, share }) => ({ name: agent, share })),
    machines: context.machines.map(({ node, share }) => ({ name: node, share })),
  };
}

/** A list of shares as the page shows it: the largest first, at most this many rows. */
const SHOWN_SHARES = 6;

/** A share row, or the rest of the list folded into one. */
export interface ShownShare extends Share {
  /** How many names an "Other" row folds; 0 for a named row. */
  readonly folded: number;
}

/**
 * The largest shares, and the rest folded into one "Other" row with their
 * summed share, so a month in twelve repositories reads as seven rows. A list
 * one longer than the limit is shown whole: folding one row hides a name for
 * nothing.
 */
export function topShares(items: readonly Share[], limit = SHOWN_SHARES): ShownShare[] {
  const sorted = [...items].sort((a, b) => b.share - a.share || a.name.localeCompare(b.name));
  if (sorted.length <= limit + 1) return sorted.map((item) => ({ ...item, folded: 0 }));
  const rest = sorted.slice(limit);
  return [
    ...sorted.slice(0, limit).map((item) => ({ ...item, folded: 0 })),
    { name: "Other", share: rest.reduce((sum, item) => sum + item.share, 0), folded: rest.length },
  ];
}

/** Prompts by local day, agent, machine and project over the period. */
export function factsRequest(period: Period): BuilderRequest {
  return {
    version: 1,
    measures: [{ name: "prompts" }],
    group_by: [
      { kind: "time", field: "created_at", bucket: "day", timezone: period.timeZone, alias: "day" },
      "agent",
      "machine",
      "project_key",
      "project_name",
    ],
    selection: { start: Date.parse(period.start), end: Date.parse(period.end) },
  };
}

const weekdays = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];

function shares(totals: Map<string, number>, all: number): Share[] {
  return [...totals]
    .map(([name, value]) => ({ name, share: all ? value / all : 0 }))
    .sort((a, b) => b.share - a.share || a.name.localeCompare(b.name));
}
function add(totals: Map<string, number>, key: string, value: number): void {
  totals.set(key, (totals.get(key) ?? 0) + value);
}

/** The facts a measures result holds; the peak hour needs the runtime. */
export function resultFacts(result: InsightResult, period: Period): Facts {
  const column = (name: string): number => result.columns.findIndex((item) => item.name === name);
  const [day, agent, machine, project, prompts] = [
    "day",
    "agent",
    "machine",
    "project",
    "prompts",
  ].map(column);
  const days = new Map<string, number>();
  const byWeekday = new Map<string, number>();
  const agents = new Map<string, number>();
  const machines = new Map<string, number>();
  const projects = new Map<string, number>();
  const projectKey = column("project_key");
  const projectName = column("project_name");
  const names = new Map<string, Set<string>>();
  for (const row of result.rows) {
    const [key, name] = [row[projectKey], row[projectName]];
    if (typeof key === "string" && typeof name === "string") {
      const keys = names.get(name) ?? new Set<string>();
      keys.add(key);
      names.set(name, keys);
    }
  }
  let total = 0;
  for (const row of result.rows) {
    const count = row[prompts ?? -1];
    const date = String(row[day ?? -1] ?? "").slice(0, 10);
    if (typeof count !== "number" || count <= 0 || !date) continue;
    total += count;
    add(days, date, count);
    add(byWeekday, weekdays[new Date(`${date}T12:00:00Z`).getUTCDay()] ?? "", count);
    add(agents, String(row[agent ?? -1] ?? "unknown"), count);
    add(machines, String(row[machine ?? -1] ?? "unknown"), count);
    const path = row[project ?? -1];
    const [key, name] = [row[projectKey], row[projectName]];
    if (typeof key === "string" && typeof name === "string")
      add(projects, (names.get(name)?.size ?? 0) > 1 ? `${name} (${key})` : name, count);
    else if (typeof path === "string" && path) add(projects, projectLabel(path), count);
  }
  const busiest = shares(byWeekday, total)[0];
  return {
    busiestWeekday: busiest?.name ?? null,
    peakHour: null,
    daysActive: days.size,
    daysInPeriod: Math.round((Date.parse(period.end) - Date.parse(period.start)) / 86_400_000),
    prompts: total,
    repositories: shares(projects, total),
    agents: shares(agents, total),
    machines: shares(machines, total),
  };
}

export const factsOptions = (period: Period, enabled: boolean) => ({
  queryKey: ["insights", "reflection-facts", period.start, period.end, period.timeZone],
  enabled,
  queryFn: async ({ signal }: { signal: AbortSignal }) =>
    resultFacts((await runBuilder(factsRequest(period), signal)).result, period),
  retry: false,
});

/** "Tuesday" for "tuesday". */
export function weekdayLabel(day: string): string {
  return day.charAt(0).toUpperCase() + day.slice(1);
}

/** "4 PM" for 16. */
export function hourLabel(hour: number): string {
  const twelve = hour % 12 || 12;
  return `${twelve} ${hour < 12 ? "AM" : "PM"}`;
}

/** "52%", never "0%" for a share that is there. */
export function percent(share: number): string {
  const value = Math.round(share * 100);
  return share > 0 && value === 0 ? "<1%" : `${value}%`;
}
