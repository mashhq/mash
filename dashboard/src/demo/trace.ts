// The demo's answers to a chat's trace: its turns and tool calls, read from
// the demo's made-up history. Runtimes and the branch are made up here: some
// tools timed by their agent, some estimated from message times, some neither.
import { type InsightResult, parseParameters, type Scalar, text } from "../lib/insights";
import { chats } from "./history";
import type { DemoChat } from "./writing";

const DAY = 86_400_000;
const MINUTE = 60_000;

/** A prompt the person went back to and asked again: where a chat branched. */
const branches: Readonly<Record<string, readonly number[]>> = { "sign-in-tokens": [8] };

/** When the message at `position` was written, as the demo's transcript dates it. */
function at(chat: DemoChat, position: number, now: number): number {
  return Math.round(now - chat.daysAgo * DAY) + (position - chat.messages.length) * 2 * MINUTE;
}

/**
 * How long a tool ran, as `[measured, estimated]`: at most one is set. Only
 * Claude Code and Codex have runtimes here. The demo's Claude Code times its
 * commands and leaves the rest to an estimate from message times, Codex times
 * everything, and neither has anything for an edit, so the release chat shows
 * measured, estimated and unknown calls together.
 */
function runtime(chat: DemoChat, name: string, position: number): [Scalar, Scalar] {
  if ((chat.agent !== "claude-code" && chat.agent !== "codex") || name === "Edit")
    return [null, null];
  const ran =
    name === "Agent"
      ? 88_000 + position * 3100
      : name === "Bash"
        ? 2400 + ((position * 7919) % 52_000)
        : 140 + ((position * 613) % 900);
  if (chat.agent === "codex" || name === "Bash") return [ran, null];
  // An estimate runs to the result's message, so it holds any wait as well.
  return [null, name === "Agent" ? ran : ran + 2600];
}

function turns(chat: DemoChat, now: number): Scalar[][] {
  const starts = chat.messages.flatMap((message, position) =>
    message.role === "user" ? [position] : [],
  );
  return starts.map((position, index) => {
    const last = (starts[index + 1] ?? chat.messages.length) - 1;
    const boundary = branches[chat.id]?.includes(position)
      ? "branch"
      : index === 0
        ? "start"
        : "user_reply";
    return [
      `${chat.id}-turn-${position}`,
      boundary,
      `${chat.id}-${position}`,
      position,
      "user",
      (chat.messages[position]?.content ?? "").slice(0, 160),
      at(chat, position, now),
      at(chat, last, now),
    ];
  });
}

function calls(chat: DemoChat, now: number): Scalar[][] {
  return chat.messages.flatMap((message, position) =>
    message.call
      ? [
          [
            `${chat.id}-tool-${position}`,
            message.call.name,
            null,
            `${chat.id}-call-${position}`,
            "completed",
            `${chat.id}-${position}`,
            position,
            at(chat, position, now),
            ...runtime(chat, message.call.name, position),
          ],
        ]
      : [],
  );
}

const shapes = {
  turns: {
    names: [
      "turn_id",
      "boundary",
      "message_id",
      "ordinal",
      "role",
      "preview",
      "started_ms",
      "ended_ms",
    ],
    rows: turns,
  },
  calls: {
    names: [
      "id",
      "tool_name",
      "tool_kind",
      "call_id",
      "status",
      "message_id",
      "ordinal",
      "started_ms",
      "duration_ms",
      "estimated_ms",
    ],
    rows: calls,
  },
};

/** The answer to one of a trace's two reads, or null for any other query. */
export function traceDemo(request: Record<string, unknown>, now: number): InsightResult | null {
  const sql = text(request.sql);
  const kind = /^\/\* trace:(turns|calls) \*\//.exec(sql)?.[1];
  if (kind !== "turns" && kind !== "calls") return null;
  const parameters = parseParameters(request.parameters);
  const chat = chats.find(
    (entry) => entry.id === parameters.chat && entry.machine === parameters.node,
  );
  const shape = shapes[kind];
  const rows = chat ? shape.rows(chat, now) : [];
  return {
    columns: shape.names.map((name, index) => ({
      name,
      type: rows.some((row) => typeof row[index] === "number") ? "INT8" : "TEXT",
    })),
    rows,
    truncated: false,
    warnings: ["Illustrative sample history. Tool runtimes are made up for this demo."],
    visualization: null,
    provenance: {
      source_revision: "demo-history-1",
      sources: chat
        ? [
            {
              id: `demo-${chat.machine}`,
              node: chat.machine,
              revision: 1,
              record_revision: "demo-1",
              schema_version: 1,
              coverage: "complete",
            },
          ]
        : [],
      sql,
      parameters,
      executed_at: new Date(now).toISOString(),
    },
  };
}
