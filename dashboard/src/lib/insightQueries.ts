import type { InsightQuery, Scalar } from "./insights";
import { addDays, dayOf, dayStart } from "./zoneDays";

export interface InsightFilters {
  readonly since: string;
  readonly until: string;
  readonly project: string;
  readonly agent: string;
  readonly machine: string;
}
export type InsightGroup = "week" | "agent" | "project" | "machine";
export type InsightMeasure = "conversations" | "messages";
const dialogue = "coalesce(m.dialogue_text, m.content)";
const agentColumn =
  "CASE WHEN c.agent = 'custom' THEN concat('custom:', split_part(c.id, ':', 2)) ELSE c.agent END";

/** The last ninety days and today, as days in the home time zone. */
export function defaultInsightFilters(timeZone: string): InsightFilters {
  const today = dayOf(Date.now(), timeZone);
  return {
    since: addDays(today, -90),
    until: today,
    project: "",
    agent: "",
    machine: "",
  };
}

/** The instant a day begins in the home time zone, or a far bound without one. */
function bound(day: string, timeZone: string, otherwise: string): string {
  const start = day ? dayStart(day, timeZone) : Number.NaN;
  return Number.isFinite(start) ? new Date(start).toISOString() : otherwise;
}
/**
 * The filters as SQL: From and Through are whole days in the home time zone,
 * so `from` and `to` are the instants those days begin and end.
 */
function where(
  filters: InsightFilters,
  timeZone: string,
  machineColumn: "c.node" | "s.node" = "c.node",
): { clause: string; parameters: Record<string, Scalar> } {
  const conditions = [
    "c.started_at >= CAST($from AS TIMESTAMPTZ)",
    "c.started_at < CAST($to AS TIMESTAMPTZ)",
  ];
  const parameters: Record<string, Scalar> = {
    from: bound(filters.since, timeZone, "0001-01-01T00:00:00Z"),
    to: bound(filters.until && addDays(filters.until, 1), timeZone, "9999-12-31T00:00:00Z"),
  };
  for (const [name, column] of [
    ["project", "c.project"],
    ["agent", "c.agent"],
    ["machine", machineColumn],
  ] as const) {
    if (filters[name]) {
      if (name === "agent" && filters.agent.startsWith("custom:")) {
        conditions.push("c.agent = 'custom' AND split_part(c.id, ':', 2) = $exporter");
        parameters.exporter = filters.agent.slice(7);
      } else {
        conditions.push(`${column} = $${name}`);
        parameters[name] = filters[name];
      }
    }
  }
  return { clause: conditions.join("\n  AND "), parameters };
}

/** Conversations or messages by group; weeks begin on Monday in the home time zone. */
export function activityQuery(
  filters: InsightFilters,
  timeZone: string,
  group: InsightGroup = "week",
  measure: InsightMeasure = "conversations",
): InsightQuery {
  const filtered = where(filters, timeZone);
  const clause = filtered.clause;
  const parameters =
    group === "week" ? { ...filtered.parameters, time_zone: timeZone } : filtered.parameters;
  const groups = {
    week: "to_char(date_trunc('week', timezone(CAST($time_zone AS TEXT), c.started_at)), 'YYYY-MM-DD')",
    agent: agentColumn,
    project: "coalesce(c.project, 'Unknown project')",
    machine: "c.node",
  };
  const messages = measure === "messages";
  const split = group === "week" ? `, ${agentColumn} AS agent` : "";
  return {
    sql: `SELECT ${groups[group]} AS ${group}${split},\n       count(*) AS ${measure}\nFROM chats c${messages ? "\nJOIN messages m ON m.source_id = c.source_id AND m.chat_id = c.id" : ""}\nWHERE ${clause}\nGROUP BY ${group === "week" ? "1, 2" : "1"}\nORDER BY 1`,
    parameters,
    chart: {
      type: group === "week" ? "stacked_bar" : "bar",
      x: group,
      y: measure,
      color: group === "week" ? "agent" : null,
      title: `${messages ? "Messages" : "Conversations"} by ${group}`,
    },
  };
}

export function evidenceQuery(filters: InsightFilters, timeZone: string): InsightQuery {
  const { clause, parameters } = where(filters, timeZone);
  return {
    sql: `SELECT c.id AS chat_id, c.node AS node_id, c.title, c.agent, c.project, c.started_at\nFROM chats c\nWHERE ${clause}\nORDER BY c.started_at DESC`,
    parameters,
  };
}

export function builtInQuery(
  report: string,
  filters: InsightFilters,
  timeZone: string,
): InsightQuery | null {
  if (report === "activity") return activityQuery(filters, timeZone);
  const { clause, parameters } = where(
    filters,
    timeZone,
    report === "open-questions" ? "s.node" : "c.node",
  );
  if (report === "repeated-instructions")
    return {
      sql: `SELECT ${dialogue} AS instruction, count(*) AS occurrences, count(DISTINCT (c.source_id, c.id)) AS conversations\nFROM messages m\nJOIN chats c ON c.source_id = m.source_id AND c.id = m.chat_id\nWHERE m.role = 'user' AND length(trim(${dialogue})) BETWEEN 10 AND 2000\n  AND ${clause}\nGROUP BY ${dialogue} HAVING count(*) > 1\nORDER BY occurrences DESC`,
      parameters,
    };
  if (report === "open-questions")
    return {
      sql: `SELECT m.id AS memory_id, m.body AS question, m.recorded_at, e.chat_id, e.message_id, s.node AS node_id\nFROM memories m\nJOIN sources s ON s.id = m.source_id\nLEFT JOIN evidence e ON e.source_id = m.source_id AND e.record_id = m.id AND e.revision = m.revision\nLEFT JOIN chats c ON c.source_id = e.source_id AND c.id = e.chat_id\nWHERE m.kind = 'open_question'\n  AND ${clause.replaceAll("c.started_at", "m.recorded_at")}\nORDER BY m.recorded_at DESC`,
      parameters,
    };
  return null;
}

export function repeatedEvidenceQuery(
  filters: InsightFilters,
  timeZone: string,
  instruction: string,
): InsightQuery {
  const { clause, parameters } = where(filters, timeZone);
  return {
    sql: `SELECT c.id AS chat_id, c.node AS node_id, m.id AS message_id, m.source_id AS source_id, c.title, c.agent, c.project, m.created_at\nFROM messages m\nJOIN chats c ON c.source_id = m.source_id AND c.id = m.chat_id\nWHERE m.role = 'user' AND nullif(${dialogue}, '') IS NOT NULL AND ${dialogue} = $instruction AND ${clause}\nORDER BY m.created_at DESC`,
    parameters: { ...parameters, instruction },
  };
}

export const reportKinds = [
  {
    id: "activity",
    title: "Activity",
    description: "Conversations across agents, projects, and machines.",
  },
  {
    id: "repeated-instructions",
    title: "Repeated instructions",
    description: "Find the guidance you keep giving your agents.",
  },
  {
    id: "recurring-problems",
    title: "Recurring problems",
    description: "Trace repeated issues and the fixes you tried.",
  },
  {
    id: "open-questions",
    title: "Open questions",
    description: "Return to decisions and questions still waiting.",
  },
  {
    id: "experiments",
    title: "Experiments",
    description: "Compare recorded measurements with their evidence.",
  },
] as const;
