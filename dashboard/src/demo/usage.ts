import type { BuilderRequest } from "../lib/insightBuilder";
import type { InsightFilters } from "../lib/insightQueries";
import { parseHistorySelection } from "../lib/insightScope";
import { type InsightResult, list, object, type Scalar, text } from "../lib/insights";
import {
  type UsageQuestion,
  usageEvidenceLimit,
  usageEvidenceQuery,
  usageQuery,
  usageQuestions,
} from "../lib/usageQueries";
import { dayOf } from "../lib/zoneDays";
import { chats } from "./history";
import type { DemoChat, DemoMessage } from "./writing";

/** The zone the demo's own pages count days in; a request names its own. */
const demoZone = "UTC";

interface Event {
  readonly message: DemoMessage;
  readonly time: number;
  readonly position: number;
}
interface Sample {
  readonly chat: DemoChat;
  readonly time: number;
  readonly value: number | null;
  readonly category: string;
  readonly missing: boolean;
}

function selectedChats(query: BuilderRequest): readonly DemoChat[] {
  const selection = query.selection;
  return chats.filter((chat) => {
    const source = `demo-${chat.machine}`;
    return (
      (!query.nodes || query.nodes.includes(chat.machine)) &&
      (!selection?.projects || selection.projects.includes(chat.project)) &&
      (!selection?.agents || selection.agents.includes(chat.agent)) &&
      (!selection?.sources || selection.sources.includes(source)) &&
      (!selection?.exclude_subagents || !chat.subagent) &&
      (!selection?.chats ||
        selection.chats.some((ref) => ref.source_id === source && ref.chat_id === chat.id))
    );
  });
}

function events(chat: DemoChat, now: number): Event[] {
  const start = Math.round(now - chat.daysAgo * 86_400_000) - chat.messages.length * 120_000;
  return chat.messages.map((message, position) => ({
    message,
    position,
    time: start + position * 120_000,
  }));
}

function inPeriod(event: Event, query: BuilderRequest): boolean {
  return (
    (query.selection?.start == null || event.time >= query.selection.start) &&
    (query.selection?.end == null || event.time < query.selection.end)
  );
}

function samples(question: UsageQuestion, query: BuilderRequest, now: number): Sample[] {
  return selectedChats(query).flatMap((chat) => {
    const all = events(chat, now);
    const selected = all.filter((event) => inPeriod(event, query));
    const base = { chat, category: "", missing: false };
    if (question === "sessions") {
      const first = selected[0];
      const last = selected.at(-1);
      return first && last
        ? [{ ...base, time: last.time, value: (last.time - first.time) / 60_000 }]
        : [];
    }
    if (question === "turns") {
      const starts = all.filter((event) => event.message.role === "user");
      return starts.flatMap((first, index) => {
        const next = starts[index + 1];
        const turn = all.filter(
          (event) => event.position >= first.position && (!next || event.position < next.position),
        );
        const last = turn.at(-1);
        if (!last || !turn.some((event) => inPeriod(event, query))) return [];
        const missing = (first.position + chat.id.length) % 7 === 0;
        return [
          {
            ...base,
            time: last.time,
            value: missing ? null : (last.time - first.time) / 1000,
            missing,
          },
        ];
      });
    }
    if (question === "tools") {
      return all.flatMap((event) => {
        const call = event.message.call;
        if (!call) return [];
        const result = all.find((candidate) => candidate.message.answers === event.position);
        const callSelected = inPeriod(event, query);
        const resultSelected = result && inPeriod(result, query);
        if (!callSelected && !resultSelected) return [];
        const missing = (event.position + chat.id.length) % 3 === 0;
        return [
          {
            ...base,
            time: result?.time ?? event.time,
            category: callSelected ? call.name : "Unknown tool",
            missing,
            value: missing ? null : 150 + ((chat.id.length * 41 + event.position * 130) % 8_000),
          },
        ];
      });
    }
    const role = question === "usage" ? "user" : "assistant";
    return selected
      .filter((event) => event.message.role === role && event.message.content.trim())
      .map((event) => {
        const missing = (event.position + chat.id.length) % 4 === 0;
        return {
          ...base,
          time: event.time,
          value: [...event.message.content].length,
          category: missing ? "Unknown model" : `Sample ${chat.agent} model`,
          missing,
        };
      });
  });
}

function groups(
  rows: readonly Sample[],
  key: (sample: Sample) => readonly Scalar[],
): Map<string, Sample[]> {
  const result = new Map<string, Sample[]>();
  for (const row of rows) {
    const id = JSON.stringify(key(row));
    const values = result.get(id) ?? [];
    values.push(row);
    result.set(id, values);
  }
  return result;
}

function statistics(rows: readonly Sample[]): readonly [number, number | null, number | null] {
  const values = rows
    .flatMap((row) => (row.value === null ? [] : [row.value]))
    .sort((a, b) => a - b);
  if (!values.length) return [0, null, null];
  const position = (values.length - 1) * 0.95;
  const lower = values[Math.floor(position)] ?? 0;
  const upper = values[Math.ceil(position)] ?? lower;
  return [
    values.length,
    values.reduce((sum, value) => sum + value, 0) / values.length,
    lower + (upper - lower) * (position % 1),
  ];
}

function durationBin(minutes: number): readonly [number, number | null] {
  const edges = [0, 5, 15, 30, 60, 120, 240];
  const index = edges.findIndex((edge) => edge > minutes);
  return index < 0 ? [240, null] : [edges[index - 1] ?? 0, edges[index] ?? null];
}

function table(
  question: UsageQuestion,
  selected: readonly Sample[],
  evidence: boolean,
  timeZone: string,
): { names: string[]; rows: Scalar[][] } {
  if (evidence) {
    const eligible =
      question === "turns" || question === "tools"
        ? selected.filter((row) => row.value !== null)
        : selected;
    return {
      names: [
        "source_id",
        "chat_id",
        "node_id",
        "title",
        "agent",
        "project",
        "units",
        "last_activity",
      ],
      rows: [...groups(eligible, ({ chat }) => [chat.machine, chat.id]).values()]
        .map((values) => {
          const first = values[0];
          if (!first) throw new Error("An evidence group must contain a sample.");
          const chat = first.chat;
          return [
            `demo-${chat.machine}`,
            chat.id,
            chat.machine,
            chat.title,
            chat.agent,
            chat.project,
            values.length,
            new Date(Math.max(...values.map((row) => row.time))).toISOString(),
          ];
        })
        .sort(
          (a, b) =>
            String(b[7]).localeCompare(String(a[7])) ||
            String(a[0]).localeCompare(String(b[0])) ||
            String(a[1]).localeCompare(String(b[1])),
        ),
    };
  }
  const keys: Record<UsageQuestion, (sample: Sample) => readonly Scalar[]> = {
    usage: (row) => [dayOf(row.time, timeZone), row.chat.agent, row.chat.machine],
    models: (row) => [row.category, row.chat.agent, row.missing],
    responses: (row) => [row.chat.agent],
    turns: (row) => [row.chat.agent],
    sessions: (row) => [...durationBin(row.value ?? 0), row.chat.agent],
    tools: (row) => [row.chat.project, row.category],
  };
  const names: Record<UsageQuestion, string[]> = {
    usage: ["day", "agent", "machine", "prompts"],
    models: ["model", "agent", "messages", "missing_model"],
    responses: ["agent", "responses", "mean_characters"],
    turns: ["agent", "turns", "timed_turns", "mean_seconds", "p95_seconds"],
    sessions: ["bin_start", "bin_end", "agent", "sessions"],
    tools: ["project", "tool_name", "calls", "measured_calls", "mean_ms", "p95_ms"],
  };
  const rows = [...groups(selected, keys[question]).values()].map((values): Scalar[] => {
    const first = values[0];
    if (!first) throw new Error("An aggregate group must contain a sample.");
    const key = keys[question](first);
    if (question === "models")
      return [first.category, first.chat.agent, values.length, first.missing];
    if (question === "responses") return [...key, values.length, statistics(values)[1]];
    if (question === "turns" || question === "tools")
      return [...key, values.length, ...statistics(values)];
    return [...key, values.length];
  });
  return { names: names[question], rows };
}

/** The zone a request buckets its days in, as the service would read it. */
function bucketZone(dimensions: unknown): string | null {
  for (const dimension of Array.isArray(dimensions) ? dimensions : []) {
    if (dimension && typeof dimension === "object" && "timezone" in dimension)
      return text(dimension.timezone);
  }
  return null;
}

function result(
  question: UsageQuestion,
  query: BuilderRequest,
  now: number,
  evidence = false,
): InsightResult {
  const { names, rows } = table(
    question,
    samples(question, query, now),
    evidence,
    bucketZone(query.group_by) ?? demoZone,
  );
  const sources = [...new Set(chats.map((chat) => chat.machine))]
    .filter((node) => !query.nodes || query.nodes.includes(node))
    .map((node) => ({
      id: `demo-${node}`,
      node,
      revision: 1,
      record_revision: "demo-1",
      schema_version: 1,
      coverage: "complete" as const,
    }));
  return {
    columns: names.map((name, index) => ({
      name,
      type: rows.some((row) => typeof row[index] === "number")
        ? "FLOAT8"
        : rows.some((row) => typeof row[index] === "boolean")
          ? "BOOL"
          : "TEXT",
    })),
    rows: evidence ? rows.slice(0, usageEvidenceLimit) : rows,
    truncated: false,
    warnings: [
      "Illustrative sample history. Model identifiers and timing measurements are made up for this demo.",
    ],
    visualization: null,
    provenance: {
      source_revision: "demo-history-1",
      sources,
      sql: "/* Illustrative fixture. Run this builder request in Ragabond to inspect generated SQL. */",
      parameters: {},
      executed_at: new Date(now).toISOString(),
      scope: query.selection ?? null,
      excluded_undated_messages: 0,
    },
  };
}

export function usageFixture(
  question: UsageQuestion,
  filters: InsightFilters,
  now: number,
): InsightResult {
  return result(question, usageQuery(question, filters, demoZone), now);
}

function sameShape(value: unknown, expected: unknown): boolean {
  if (value === expected) return true;
  if (Array.isArray(value) && Array.isArray(expected))
    return (
      value.length === expected.length &&
      value.every((item, index) => sameShape(item, expected[index]))
    );
  if (!value || !expected || typeof value !== "object" || typeof expected !== "object")
    return false;
  const actual = object(value);
  const template = object(expected);
  return (
    Object.keys(actual).length === Object.keys(template).length &&
    Object.keys(template).every((key) => sameShape(actual[key], template[key]))
  );
}

export function usageDemo(value: unknown, now: number): InsightResult | null {
  const request = object(value);
  const { nodes, selection, ...shape } = request;
  const filters = { since: "", until: "", project: "", agent: "", machine: "" };
  const evidence = request.evidence !== undefined;
  const zone = bucketZone(request.group_by) ?? demoZone;
  for (const { id } of usageQuestions) {
    const query = evidence ? usageEvidenceQuery(id, filters, zone) : usageQuery(id, filters, zone);
    const { selection: _selection, ...expected } = query;
    if (!sameShape(shape, expected)) continue;
    return result(
      id,
      {
        ...query,
        selection: parseHistorySelection(selection),
        ...(nodes === undefined ? {} : { nodes: list(nodes).map(text) }),
      },
      now,
      evidence,
    );
  }
  return null;
}
