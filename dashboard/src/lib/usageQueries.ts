import { isAgent } from "./api";
import type { InsightFilters } from "./insightQueries";
import type { InsightQuery } from "./insights";

export const usageQuestions = [
  {
    id: "usage",
    label: "Prompting",
    description: "User messages with dialogue, by their recorded UTC date.",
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

function dateBound(value: string): number {
  const timestamp = Date.parse(`${value}T00:00:00.000Z`);
  if (!Number.isFinite(timestamp) || new Date(timestamp).toISOString().slice(0, 10) !== value)
    throw new Error("Choose a valid date for the usage period.");
  return timestamp;
}

function scope(filters: InsightFilters): Pick<InsightQuery, "selection" | "nodes"> {
  const start = filters.since ? dateBound(filters.since) : undefined;
  const end = filters.until ? dateBound(filters.until) + 86_400_000 : undefined;
  if (start !== undefined && end !== undefined && start >= end)
    throw new Error("The usage period must end on or after its first day.");
  if (filters.agent && !isAgent(filters.agent)) throw new Error("Choose an available agent.");
  return {
    ...(filters.machine ? { nodes: [filters.machine] } : {}),
    selection: {
      ...(start === undefined ? {} : { start }),
      ...(end === undefined ? {} : { end }),
      ...(filters.project ? { projects: [filters.project] } : {}),
      ...(isAgent(filters.agent) ? { agents: [filters.agent] } : {}),
    },
  };
}

const messageJoin = "JOIN chats c ON c.source_id = m.source_id AND c.id = m.chat_id";
const turnJoin = "JOIN chats c ON c.source_id = t.source_id AND c.id = t.chat_id";
const validTurn = "t.created_at IS NOT NULL AND t.updated_at >= t.created_at";
const turnSeconds = `CASE WHEN ${validTurn} THEN extract(epoch FROM t.updated_at - t.created_at) END`;
const measuredTool = "t.duration_status = 'measured' AND t.duration_ms IS NOT NULL";
const toolMilliseconds = `CASE WHEN ${measuredTool} THEN t.duration_ms END`;

// Match the SDK's inactivity sessions, including its stable event ordering.
const sessions = `WITH ordered AS (
  SELECT source_id, chat_id, id, ordinal, created_at,
    lag(created_at) OVER (
      PARTITION BY source_id, chat_id ORDER BY created_at, ordinal, id
    ) AS previous_at
  FROM messages WHERE created_at IS NOT NULL
), boundaries AS (
  SELECT *, CASE WHEN previous_at IS NULL
    OR extract(epoch FROM created_at - previous_at) > 1800
    THEN 1 ELSE 0 END AS starts_session
  FROM ordered
), numbered AS (
  SELECT *, sum(starts_session) OVER (
    PARTITION BY source_id, chat_id
    ORDER BY created_at, ordinal, id ROWS UNBOUNDED PRECEDING
  ) AS session_number
  FROM boundaries
), sessions AS (
  SELECT source_id, chat_id, session_number,
    max(created_at) AS ended_at,
    extract(epoch FROM max(created_at) - min(created_at)) / 60.0 AS minutes
  FROM numbered GROUP BY source_id, chat_id, session_number
)`;

const queries: Record<UsageQuestion, string> = {
  usage: `SELECT to_char(date_trunc('day', m.created_at), 'YYYY-MM-DD') AS day,
  c.agent, c.node AS machine, count(*) AS prompts
FROM messages m ${messageJoin}
WHERE m.role = 'user' AND m.has_dialogue AND m.created_at IS NOT NULL
GROUP BY 1, 2, 3 ORDER BY 1, 2, 3`,
  models: `SELECT coalesce(nullif(m.model_id, ''), 'Unknown model') AS model,
  c.agent, count(*) AS messages,
  nullif(m.model_id, '') IS NULL AS missing_model
FROM messages m ${messageJoin}
WHERE m.role = 'assistant' AND m.has_dialogue
GROUP BY 1, 2, 4 ORDER BY messages DESC, model, c.agent, missing_model`,
  responses: `SELECT c.agent, count(*) AS responses,
  avg(m.dialogue_characters)::double precision AS mean_characters
FROM messages m ${messageJoin}
WHERE m.role = 'assistant' AND m.has_dialogue
GROUP BY c.agent ORDER BY mean_characters DESC, c.agent`,
  turns: `SELECT c.agent, count(*) AS turns,
  count(*) FILTER (WHERE ${validTurn}) AS timed_turns,
  avg(${turnSeconds})::double precision AS mean_seconds,
  percentile_cont(0.95) WITHIN GROUP (ORDER BY ${turnSeconds}) AS p95_seconds
FROM turns t ${turnJoin}
GROUP BY c.agent ORDER BY mean_seconds DESC NULLS LAST, c.agent`,
  sessions: `${sessions}, binned AS (
  SELECT s.*, c.agent,
    CASE WHEN minutes < 5 THEN 0 WHEN minutes < 15 THEN 5
      WHEN minutes < 30 THEN 15 WHEN minutes < 60 THEN 30
      WHEN minutes < 120 THEN 60 WHEN minutes < 240 THEN 120 ELSE 240 END AS bin_start,
    CASE WHEN minutes < 5 THEN 5 WHEN minutes < 15 THEN 15
      WHEN minutes < 30 THEN 30 WHEN minutes < 60 THEN 60
      WHEN minutes < 120 THEN 120 WHEN minutes < 240 THEN 240 ELSE NULL END AS bin_end
  FROM sessions s JOIN chats c ON c.source_id = s.source_id AND c.id = s.chat_id
)
SELECT bin_start, bin_end, agent, count(*) AS sessions
FROM binned GROUP BY bin_start, bin_end, agent ORDER BY bin_start, agent`,
  tools: `SELECT c.project, coalesce(t.tool_name, 'Unknown tool') AS tool_name,
  count(*) AS calls, count(*) FILTER (WHERE ${measuredTool}) AS measured_calls,
  avg(${toolMilliseconds})::double precision AS mean_ms,
  percentile_cont(0.95) WITHIN GROUP (ORDER BY ${toolMilliseconds}) AS p95_ms
FROM tool_calls t ${turnJoin}
GROUP BY c.project, coalesce(t.tool_name, 'Unknown tool')
ORDER BY mean_ms DESC NULLS LAST, c.project, tool_name`,
};

export function usageQuery(question: UsageQuestion, filters: InsightFilters): InsightQuery {
  return {
    ...scope(filters),
    sql: `/* usage:${question} */\n${queries[question]}`,
    parameters: {},
  };
}

export function usageEvidenceQuery(question: UsageQuestion, filters: InsightFilters): InsightQuery {
  let prefix = "WITH";
  let relation = "messages m";
  let alias = "m";
  let condition = "m.role = 'user' AND m.has_dialogue AND m.created_at IS NOT NULL";
  let lastActivity = "m.created_at";
  if (question === "models" || question === "responses")
    condition = "m.role = 'assistant' AND m.has_dialogue";
  if (question === "turns") {
    relation = "turns t";
    alias = "t";
    condition = validTurn;
    lastActivity = "t.updated_at";
  }
  if (question === "tools") {
    relation =
      "tool_calls t JOIN messages m ON m.source_id = t.source_id AND m.id = t.duration_message_id";
    alias = "t";
    condition = measuredTool;
    lastActivity = "m.created_at";
  }
  if (question === "sessions") {
    prefix = `${sessions},`;
    relation = "sessions s";
    alias = "s";
    condition = "TRUE";
    lastActivity = "s.ended_at";
  }
  return {
    ...scope(filters),
    sql: `/* usage-evidence:${question} */\n${prefix} matched AS (
  SELECT ${alias}.source_id, ${alias}.chat_id,
    count(*) AS units, max(${lastActivity}) AS last_activity
  FROM ${relation}
  WHERE ${condition}
  GROUP BY ${alias}.source_id, ${alias}.chat_id
  ORDER BY last_activity DESC NULLS LAST, ${alias}.source_id, ${alias}.chat_id
  LIMIT ${usageEvidenceLimit}
)
SELECT c.source_id, c.id AS chat_id, c.node AS node_id,
  c.title, c.agent, c.project, e.units, e.last_activity
FROM matched e JOIN chats c ON c.source_id = e.source_id AND c.id = e.chat_id
ORDER BY e.last_activity DESC NULLS LAST, c.source_id, c.id`,
    parameters: {},
  };
}
