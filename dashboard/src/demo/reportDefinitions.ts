// Validate the demo editor's definitions before keeping them in this browser session.
import { list, object, text } from "../lib/insights";
import type { ReportDefinition, ReportSection, SectionKind } from "../lib/reportDocuments";
import type { Wire } from "../lib/routes";
import { addDays, dayOf, dayStart, zoneMidnight } from "../lib/zoneDays";

const kinds: SectionKind[] = [
  "summary",
  "numbers",
  "topics",
  "chat_map",
  "priorities",
  "observations",
  "projects",
  "memories",
  "leaned_on",
  "friction",
  "automations",
  "questions",
  "time_pattern",
  "activity",
];
const providers: Wire["Provider"][] = [
  "claude-code",
  "codex",
  "opencode",
  "copilot",
  "cursor",
  "antigravity",
  "custom",
];

function integer(value: unknown, min: number, max: number): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < min || value > max)
    throw new Error("Choose a number within the report's limits.");
  return value;
}
function boolean(value: unknown): boolean {
  if (typeof value !== "boolean") throw new Error("Choose an enabled or disabled setting.");
  return value;
}
function strings(value: unknown): string[] | null {
  if (value == null) return null;
  const values = list(value).map(text);
  if (!values.length || values.length > 1000 || values.some((value) => !value.trim()))
    throw new Error("Choose at least one valid scope value, or use all.");
  return [...new Set(values)].sort();
}
function date(value: unknown): string {
  const day = text(value);
  if (!Number.isFinite(dayStart(day, "UTC"))) throw new Error("Choose a calendar date.");
  return day;
}

function period(value: unknown): ReportDefinition["period"] {
  const row = object(value);
  if (row.mode === "rolling") return { mode: "rolling", days: integer(row.days, 1, 366) };
  if (row.mode === "fixed") {
    const start = date(row.start),
      through = date(row.through);
    const days = (dayStart(through, "UTC") - dayStart(start, "UTC")) / 86400000;
    if (days < 0 || days >= 366) throw new Error("Choose between one and 366 calendar days.");
    return { mode: "fixed", start, through };
  }
  if (row.mode !== "month") throw new Error("Choose month, dates or rolling days.");
  const month = row.month == null ? null : date(row.month);
  if (month && !month.endsWith("-01")) throw new Error("A month starts on its first day.");
  return { mode: "month", month, offset: integer(row.offset ?? -1, -1200, 0) };
}

export function definition(
  value: unknown,
  pinned: (id: string, revision: number) => Wire["Definition"],
): ReportDefinition {
  const row = object(value),
    rawScope = object(row.scope);
  const name = text(row.name),
    time_zone = text(row.time_zone);
  if (!name.trim() || name.length > 160)
    throw new Error("Give the report a title of at most 160 characters.");
  dayOf(0, time_zone); // Intl rejects unknown IANA zones.
  const agents = strings(rawScope.agents);
  if (agents?.some((agent) => !providers.some((provider) => provider === agent)))
    throw new Error("Choose a known agent type.");
  const scope: ReportDefinition["scope"] = {
    projects: strings(rawScope.projects),
    nodes: strings(rawScope.nodes),
    exporters: strings(rawScope.exporters),
    sources: strings(rawScope.sources),
    agents: agents === null ? null : providers.filter((provider) => agents.includes(provider)),
    exclude_subagents: boolean(rawScope.exclude_subagents),
  };
  const sections: ReportSection[] = list(row.sections).map((value) => {
    const item = object(value),
      id = text(item.id);
    if (!/^[a-z][a-z0-9_-]{0,63}$/.test(id))
      throw new Error("Give each section a valid identifier.");
    const width = item.width;
    if (width !== "normal" && width !== "wide") throw new Error("Choose a normal or wide section.");
    const base: Pick<ReportSection, "id" | "width" | "enabled"> = {
      id,
      width,
      enabled: boolean(item.enabled),
    };
    if (item.type === "chart") {
      const chart_id = text(item.chart_id),
        chart_revision = integer(item.chart_revision, 1, Number.MAX_SAFE_INTEGER);
      return {
        ...base,
        type: "chart",
        chart_id,
        chart_revision,
        definition: pinned(chart_id, chart_revision),
      };
    }
    if (item.type === "question") {
      const question = text(item.question);
      if (!question.trim() || question.length > 500)
        throw new Error("Write a question of at most 500 characters.");
      const plan = item.plan == null ? null : (object(item.plan) as Wire["QuestionPlan"]);
      const planned_at = item.planned_at == null ? null : text(item.planned_at);
      const period = item.period ?? "report";
      if (period !== "report" && period !== "all_history")
        throw new Error("Choose the report period or all history for a question.");
      return { ...base, type: "question", question, period, ...(plan ? { plan, planned_at } : {}) };
    }
    const kind = kinds.find((kind) => kind === item.kind);
    if (item.type !== "builtin" || !kind) throw new Error("Choose a known report section.");
    return { ...base, type: "builtin", kind };
  });
  if (!sections.length || sections.length > 40 || !sections.some((section) => section.enabled))
    throw new Error("Include between one and 40 sections, with at least one enabled.");
  const builtins = sections.flatMap((section) =>
    section.type === "builtin" ? [section.kind] : [],
  );
  if (
    new Set(sections.map((section) => section.id)).size !== sections.length ||
    new Set(builtins).size !== builtins.length
  )
    throw new Error("Include each built-in section once and use distinct identifiers.");
  return { name, scope, sections, time_zone, period: period(row.period) };
}

export function resolve(definition: ReportDefinition, now: number): Wire["Period"] {
  const { period, time_zone } = definition;
  const today = dayOf(now, time_zone);
  let start: number, end: number;
  if (period.mode === "month") {
    const first =
      period.month ??
      new Date(
        Date.UTC(Number(today.slice(0, 4)), Number(today.slice(5, 7)) - 1 + period.offset, 1),
      )
        .toISOString()
        .slice(0, 10);
    start = dayStart(first, time_zone);
    end = zoneMidnight(Number(first.slice(0, 4)), Number(first.slice(5, 7)), 1, time_zone);
  } else {
    start = dayStart(
      period.mode === "fixed" ? period.start : addDays(today, 1 - period.days),
      time_zone,
    );
    end = dayStart(addDays(period.mode === "fixed" ? period.through : today, 1), time_zone);
  }
  return { start: new Date(start).toISOString(), end: new Date(end).toISOString(), time_zone };
}
