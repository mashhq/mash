// What a chat's trace reads: its stored turns and its tool calls, through the
// same bounded read-only analytical route the Usage charts use. Nothing is
// derived by a model and nothing is written. A runtime the agent recorded and
// an estimate from message times are read as two separate values; a call with
// neither has no duration.

import { spaced } from "./toolcalls";
import type { Scalar, TraceAnswer, TraceQuery } from "./traceRead";

/** How a turn began, as Mash derived it from the chat's ancestry. */
export type TurnBoundary = "start" | "user_reply" | "branch" | "orphan";

/** One stored turn, with the message that opens it. */
export interface TurnRow {
  readonly id: string;
  readonly boundary: TurnBoundary;
  readonly messageId: string;
  readonly ordinal: number;
  readonly role: string;
  /** The opening message's first words: archived text, shown as text only. */
  readonly preview: string;
  readonly startMs?: number;
  readonly endMs?: number;
}

/**
 * One stored tool call. `durationMs` is set only where the agent measured the
 * runtime, `estimatedMs` only where Mash derived one from message times; a
 * call never has both.
 */
export interface CallRow {
  readonly id: string;
  /** The tool's name; where the agent records none, the kind of call, such
   * as "command execution"; "Tool" when it records neither. */
  readonly name: string;
  /** The provider's ID for the call, which a subagent's marker repeats. */
  readonly callId?: string;
  readonly status?: string;
  readonly messageId: string;
  readonly ordinal: number;
  readonly startMs?: number;
  readonly durationMs?: number;
  /**
   * The time between the message that made the call and the one carrying its
   * result: an upper bound on the runtime, never a measurement.
   */
  readonly estimatedMs?: number;
}

/** The most rows one trace reads; a longer chat says it was cut short. */
export const TRACE_ROWS = 5000;
const limits = { max_rows: TRACE_ROWS, max_bytes: 2_000_000, timeout_ms: 10_000 };
const milliseconds = (column: string): string => `(extract(epoch FROM ${column}) * 1000)::bigint`;

const turnsSql = `/* trace:turns */
WITH members AS (
  SELECT m.source_id, m.turn_id, m.id, m.ordinal, m.role,
    left(coalesce(m.dialogue_text, m.content), 160) AS preview,
    row_number() OVER (PARTITION BY m.source_id, m.turn_id ORDER BY m.ordinal) AS position
  FROM messages m JOIN chats c ON c.source_id = m.source_id AND c.id = m.chat_id
  WHERE m.chat_id = $chat AND c.node = $node AND m.turn_id IS NOT NULL
)
SELECT t.id AS turn_id, t.boundary, f.id AS message_id, f.ordinal, f.role, f.preview,
  ${milliseconds("t.created_at")} AS started_ms,
  ${milliseconds("t.updated_at")} AS ended_ms
FROM turns t
JOIN members f ON f.source_id = t.source_id AND f.turn_id = t.id AND f.position = 1
WHERE t.chat_id = $chat
ORDER BY f.ordinal, t.id`;

// The call's message is joined by its identity alone. Also naming the chat in
// that join looks tighter, but on real history it turned a two-second read of
// a chat with thousands of calls into one that ran out of time.
const callsSql = `/* trace:calls */
SELECT t.id AS id, t.tool_name, t.tool_kind, t.call_id, t.status,
  m.id AS message_id, m.ordinal,
  ${milliseconds("coalesce(t.started_at, m.created_at)")} AS started_ms,
  CASE WHEN t.duration_status = 'measured' THEN t.duration_ms::double precision END AS duration_ms,
  CASE WHEN t.duration_status = 'derived' THEN t.duration_ms::double precision END AS estimated_ms
FROM tool_calls t
JOIN chats c ON c.source_id = t.source_id AND c.id = t.chat_id
JOIN messages m ON m.source_id = t.source_id
  AND m.id = coalesce(t.call_message_id, t.result_message_id)
WHERE t.chat_id = $chat AND c.node = $node
ORDER BY m.ordinal, t.id`;

/** The two reads of one chat's trace, on the machine it came from. */
export function traceQueries(
  chat: string,
  node: string,
): { readonly turns: TraceQuery; readonly calls: TraceQuery } {
  const parameters = { chat, node };
  const scope = { nodes: [node], parameters, limits };
  return { turns: { ...scope, sql: turnsSql }, calls: { ...scope, sql: callsSql } };
}

type Cells = (name: string) => Scalar;
function rows(result: TraceAnswer): Cells[] {
  const at = new Map(result.columns.map((column, index) => [column.name, index]));
  return result.rows.map((row) => (name) => {
    const index = at.get(name);
    if (index === undefined) throw new Error(`Mash returned a trace without its ${name} column.`);
    return row[index] ?? null;
  });
}
function text(value: Scalar): string {
  if (typeof value !== "string") throw new Error("Mash returned an invalid trace identity.");
  return value;
}
/** A finite, non-negative number, or nothing: a missing time is not zero. */
function measure(value: Scalar): number | undefined {
  const number = typeof value === "string" && value.trim() !== "" ? Number(value) : value;
  return typeof number === "number" && Number.isFinite(number) && number >= 0 ? number : undefined;
}
function position(value: Scalar): number {
  const number = measure(value);
  if (number === undefined) throw new Error("Mash returned an invalid trace position.");
  return number;
}
function named(value: Scalar): string | undefined {
  return typeof value === "string" && value.trim() ? value : undefined;
}
function boundary(value: Scalar): TurnBoundary {
  return value === "user_reply" || value === "branch" || value === "orphan" ? value : "start";
}
const optional = <K extends string, V>(key: K, value: V | undefined): { [P in K]?: V } =>
  value === undefined ? {} : ({ [key]: value } as { [P in K]?: V });

/** A measured runtime wins: an estimate is kept only where there is none. */
function lengths(
  measured?: number,
  estimated?: number,
): Pick<CallRow, "durationMs" | "estimatedMs"> {
  if (measured !== undefined) return { durationMs: measured };
  return optional("estimatedMs", estimated);
}

export function parseTurns(result: TraceAnswer): TurnRow[] {
  return rows(result).map((cell) => ({
    id: text(cell("turn_id")),
    boundary: boundary(cell("boundary")),
    messageId: text(cell("message_id")),
    ordinal: position(cell("ordinal")),
    role: text(cell("role")),
    preview: typeof cell("preview") === "string" ? text(cell("preview")) : "",
    ...optional("startMs", measure(cell("started_ms"))),
    ...optional("endMs", measure(cell("ended_ms"))),
  }));
}

export function parseCalls(result: TraceAnswer): CallRow[] {
  return rows(result).map((cell) => {
    const callId = cell("call_id");
    const status = cell("status");
    return {
      id: text(cell("id")),
      name: named(cell("tool_name")) ?? spaced(named(cell("tool_kind"))) ?? "Tool",
      ...(typeof callId === "string" && callId ? { callId } : {}),
      ...(typeof status === "string" && status ? { status } : {}),
      messageId: text(cell("message_id")),
      ordinal: position(cell("ordinal")),
      ...optional("startMs", measure(cell("started_ms"))),
      ...lengths(measure(cell("duration_ms")), measure(cell("estimated_ms"))),
    };
  });
}
