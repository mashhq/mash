import type { InsightQuery, Scalar } from "./insights";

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

export function defaultInsightFilters(): InsightFilters {
  const until = new Date();
  const since = new Date(until);
  since.setUTCDate(since.getUTCDate() - 90);
  return {
    since: since.toISOString().slice(0, 10),
    until: until.toISOString().slice(0, 10),
    project: "",
    agent: "",
    machine: "",
  };
}

function where(filters: InsightFilters): { clause: string; parameters: Record<string, Scalar> } {
  const end = new Date(filters.until || "9999-12-30");
  end.setUTCDate(end.getUTCDate() + 1);
  const conditions = [
    "c.started_at >= CAST($from AS TIMESTAMPTZ)",
    "c.started_at < CAST($to AS TIMESTAMPTZ)",
  ];
  const parameters: Record<string, Scalar> = {
    from: filters.since || "0001-01-01",
    to: end.toISOString().slice(0, 10),
  };
  for (const [name, column] of [
    ["project", "c.project"],
    ["agent", "c.agent"],
    ["machine", "s.node"],
  ] as const) {
    if (filters[name]) {
      conditions.push(`${column} = $${name}`);
      parameters[name] = filters[name];
    }
  }
  return { clause: conditions.join("\n  AND "), parameters };
}

export function activityQuery(
  filters: InsightFilters,
  group: InsightGroup = "week",
  measure: InsightMeasure = "conversations",
): InsightQuery {
  const { clause, parameters } = where(filters);
  const groups = {
    week: "to_char(date_trunc('week', c.started_at), 'YYYY-MM-DD')",
    agent: "c.agent",
    project: "coalesce(c.project, 'Unknown project')",
    machine: "s.node",
  };
  const messages = measure === "messages";
  const split = group === "week" ? ", c.agent AS agent" : "";
  return {
    sql: `SELECT ${groups[group]} AS ${group}${split},\n       count(*) AS ${measure}\nFROM chats c\nJOIN sources s ON s.id = c.source_id${messages ? "\nJOIN messages m ON m.source_id = c.source_id AND m.chat_id = c.id" : ""}\nWHERE ${clause}\nGROUP BY ${group === "week" ? "1, 2" : "1"}\nORDER BY 1`,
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

export function evidenceQuery(filters: InsightFilters): InsightQuery {
  const { clause, parameters } = where(filters);
  return {
    sql: `SELECT c.id AS chat_id, s.node AS node_id, c.title, c.agent, c.project, c.started_at\nFROM chats c\nJOIN sources s ON s.id = c.source_id\nWHERE ${clause}\nORDER BY c.started_at DESC`,
    parameters,
  };
}

export function builtInQuery(report: string, filters: InsightFilters): InsightQuery | null {
  if (report === "activity") return activityQuery(filters);
  const { clause, parameters } = where(filters);
  if (report === "repeated-instructions")
    return {
      sql: `SELECT ${dialogue} AS instruction, count(*) AS occurrences, count(DISTINCT (c.source_id, c.id)) AS conversations\nFROM messages m\nJOIN chats c ON c.source_id = m.source_id AND c.id = m.chat_id\nJOIN sources s ON s.id = c.source_id\nWHERE m.role = 'user' AND length(trim(${dialogue})) BETWEEN 10 AND 2000\n  AND ${clause}\nGROUP BY ${dialogue} HAVING count(*) > 1\nORDER BY occurrences DESC`,
      parameters,
    };
  if (report === "open-questions")
    return {
      sql: `SELECT m.id AS memory_id, m.body AS question, m.recorded_at, e.chat_id, e.message_id, s.node AS node_id\nFROM memories m\nJOIN sources s ON s.id = m.source_id\nLEFT JOIN evidence e ON e.source_id = m.source_id AND e.record_id = m.id AND e.revision = m.revision\nLEFT JOIN chats c ON c.source_id = e.source_id AND c.id = e.chat_id\nWHERE m.kind = 'open_question'\n  AND ${clause.replaceAll("c.started_at", "m.recorded_at")}\nORDER BY m.recorded_at DESC`,
      parameters,
    };
  return null;
}

export function repeatedEvidenceQuery(filters: InsightFilters, instruction: string): InsightQuery {
  const { clause, parameters } = where(filters);
  return {
    sql: `SELECT c.id AS chat_id, s.node AS node_id, m.id AS message_id, m.source_id AS source_id, c.title, c.agent, c.project, m.created_at\nFROM messages m\nJOIN chats c ON c.source_id = m.source_id AND c.id = m.chat_id\nJOIN sources s ON s.id = c.source_id\nWHERE m.role = 'user' AND nullif(${dialogue}, '') IS NOT NULL AND ${dialogue} = $instruction AND ${clause}\nORDER BY m.created_at DESC`,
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
