// Answers dashboard requests from demo history, validated by the real API parsers in tests.

import type { Answer, ReadPath } from "../lib/routes";
import type { Transport } from "../lib/transport";
import { chats, type DemoChat, type DemoMessage, localMachine } from "./history";
import { insightDemo, insightReads } from "./insights";
import { record, recordList } from "./memory";
import { records } from "./records";
import { messageMatcher, searchSnippet, terms } from "./search";
import { streamed } from "./stream";
import { firstRun, fleet, fleetJobs, machine, settings, status } from "./system";
import tools from "./tools.json";

export { terms };

const DAY = 86_400_000;
const MINUTE = 60_000;

/** What the demo sends back: a status and a JSON body. */
export interface Reply {
  readonly status: number;
  readonly body: unknown;
}
/** A request the demo turns down, with the reason shown to the reader. */
class Refusal {
  constructor(
    readonly status: number,
    readonly message: string,
  ) {}
}
const refuse = (status: number, message: string): Refusal => new Refusal(status, message);
const notInDemo = (what: string): Refusal =>
  refuse(403, `${what} is switched off in the demo. Install Mash to use it on your own history.`);

function updatedAt(chat: DemoChat, now: number): number {
  return Math.round(now - chat.daysAgo * DAY);
}
function createdAt(chat: DemoChat, now: number): number {
  return updatedAt(chat, now) - chat.messages.length * 2 * MINUTE;
}
const callId = (chat: DemoChat, position: number): string => `${chat.id}-call-${position}`;
function row(chat: DemoChat, now: number): Answer<"/api/chats">["chats"][number] {
  const marker = chat.subagent;
  const parent = marker && chats.find((candidate) => candidate.id === marker.parent);
  const subagents = chats.filter((candidate) => candidate.subagent?.parent === chat.id).length;
  return {
    chat_id: chat.id,
    provider: chat.agent,
    node_id: chat.machine,
    title: chat.title,
    project: chat.project,
    repository: chat.repository,
    created_at: createdAt(chat, now),
    updated_at: updatedAt(chat, now),
    ...(subagents ? { subagents } : {}),
    ...(marker
      ? {
          subagent: {
            parent_chat_id: marker.parent,
            ...(parent ? { parent_title: parent.title } : {}),
            label: marker.label,
            role: marker.role,
            ...(marker.finished === undefined ? {} : { finished: marker.finished }),
            ...(parent && marker.spawnedAt !== undefined
              ? { spawn_call_id: callId(parent, marker.spawnedAt) }
              : {}),
          },
        }
      : {}),
  };
}
const messageId = (chat: DemoChat, position: number): string => `${chat.id}-${position}`;
function message(
  chat: DemoChat,
  entry: DemoMessage,
  position: number,
  now: number,
): Answer<"/api/chat">["messages"][number] {
  return {
    id: messageId(chat, position),
    ordinal: position,
    role: entry.role,
    content: entry.content,
    created_at: createdAt(chat, now) + position * 2 * MINUTE,
    ...(entry.call
      ? { tools: { tool_calls: [{ ...entry.call, call_id: callId(chat, position) }] } }
      : {}),
    ...(entry.answers === undefined
      ? {}
      : { tools: { tool_results: [{ call_id: callId(chat, entry.answers), is_error: false }] } }),
  };
}
function messages(chat: DemoChat, now: number) {
  return chat.messages.map((entry, position) => message(chat, entry, position, now));
}

function list(params: URLSearchParams, key: string): string[] {
  return (params.get(key) ?? "").split(",").filter(Boolean);
}

function search(params: URLSearchParams, now: number): Answer<"/api/search"> | Refusal {
  if (params.get("intent") === "related-discussion") return notInDemo("Search by meaning");
  const query = params.get("q") ?? "";
  const match = messageMatcher(query);
  const agents = list(params, "provider");
  const machines = list(params, "machine");
  const projects = list(params, "project");
  const days = params.get("days");
  const since = days === null ? 0 : now - Number(days) * DAY;
  const results = chats
    .filter(
      (chat) =>
        (!agents.length || agents.includes(chat.agent)) &&
        (!machines.length || machines.includes(chat.machine)) &&
        (!projects.length || projects.includes(chat.project)) &&
        updatedAt(chat, now) >= since &&
        // As Mash does, subagent chats are left out unless the search asks.
        (!chat.subagent || params.get("include_subagents") === "true"),
    )
    .flatMap((chat) => {
      const matches = chat.messages.flatMap((entry, position) => {
        if (entry.role === "tool") return [];
        const at = match(entry.content);
        return at === undefined ? [] : [{ entry, position, at }];
      });
      const shown = matches[0];
      if (!shown) return [];
      return [
        {
          score: matches.length - chat.daysAgo / 100,
          result: {
            ...row(chat, now),
            score: 0,
            matches: [
              {
                message_id: messageId(chat, shown.position),
                node_id: chat.machine,
                role: shown.entry.role,
                created_at: createdAt(chat, now) + shown.position * 2 * MINUTE,
                copies: [{ message_id: messageId(chat, shown.position), node_id: chat.machine }],
                fusion_score: 0,
                rerank_score: null,
                projection_span: { start_char: 0, end_char: shown.entry.content.length },
                snippet: searchSnippet(shown.entry.content, shown.at),
              },
            ],
          },
        },
      ];
    })
    .sort((a, b) => b.score - a.score)
    .map((scored) => scored.result);
  return {
    query,
    intent: "exact-mention",
    realized_mode: "lexical",
    unit: "chats",
    shared: true,
    results,
    next_offset: null,
    notice:
      "Demo search matches exact words and phrases. Installed Mash also supports prefixes, small typos, and optional search by meaning.",
  };
}

function chatOf(id: string | null): DemoChat | undefined {
  return chats.find((chat) => chat.id === id);
}
function transcript(params: URLSearchParams, now: number): Answer<"/api/chat"> | Refusal {
  const chat = chatOf(params.get("id"));
  if (!chat) return refuse(404, "That chat is not in the demo's history.");
  const offset = Number(params.get("offset") ?? 0);
  const limit = Number(params.get("limit") ?? 100);
  return { id: chat.id, messages: messages(chat, now).slice(offset, offset + limit) };
}
function view(params: URLSearchParams, now: number): Answer<"/api/view"> | Refusal {
  const id = params.get("id") ?? "";
  const chat = chats.find((candidate) => id.startsWith(`${candidate.id}-`));
  if (!chat) return refuse(404, "That message is not in the demo's history.");
  return { id, messages: messages(chat, now) };
}

type Read<P extends ReadPath> = (params: URLSearchParams, now: number) => Answer<P> | Refusal;

// Every contracted read route must have a typed demo answer or refusal.
const reads: { readonly [P in ReadPath]: Read<P> } = {
  ...insightReads,
  "/api/health": () => ({ build: tools.build_revision }),
  "/api/assistant": () => ({ enabled: false, model: null }), // the demo has no model to ask
  "/api/assistant/models": () => refuse(404, "No assistant is configured in the demo."),
  "/api/chats": (_, now) => ({
    local_node: localMachine,
    truncated: false,
    shared_error: null,
    shared_only: false,
    joined: true,
    chats: chats.map((chat) => row(chat, now)),
  }),
  "/api/search": search,
  "/api/search/live": search, // the demo's search is already instant
  "/api/chat": transcript,
  "/api/view": view,
  "/api/open-in": () => ({ link: null }), // the demo opens no agent apps
  // The demo's laptop shares nothing, so it has no shared server to read or manage.
  "/api/shared/server": () => ({ admin_key: false, may_change: false }),
  "/api/shared/admin": () => refuse(404, "The demo has no shared server."),
  "/api/viewing": () => ({ machines: [] }), // the demo's machines are published copies
  "/api/records": recordList,
  "/api/record": (params, now) => {
    const entry = records.find((candidate) => candidate.id === params.get("id"));
    return entry
      ? record(entry, now, params.has("node"))
      : refuse(404, "That memory is not in the demo.");
  },
  "/api/status": status,
  "/api/console/tools": () => tools,
  "/api/console/call": () => notInDemo("Running tools"),
  "/api/services/access": () => ({ authentication_required: false, local_node: localMachine }),
  "/api/services": (_, now) => ({ machines: [machine(now)] }),
  "/api/services/local": (_, now) => machine(now),
  "/api/services/settings": settings,
  "/api/projects/choices": () => ({ pinned: [], hidden: [], editable: false }), // the demo changes nothing
  "/api/services/setup": firstRun,
  "/api/services/fleet": fleet,
  "/api/services/fleet/jobs": fleetJobs,
  "/api/services/operations": () => [],
  "/api/services/log": () => refuse(404, "No configured log source for this service"),
  "/api/services/installation": () => ({
    build: tools.build_revision,
    agents: (["claude-code", "codex"] as const).map((name) => ({
      agent: name,
      expected: true,
      connected: true,
      steps: (["plugin", "skill", "mcp"] as const).map((component) => ({
        component,
        state: "present" as const,
        message: "Installed and readable.",
        remediation: null,
      })),
    })),
  }),
};
function isRead(path: string): path is ReadPath {
  return Object.hasOwn(reads, path);
}

/** The answer `mash dash` would give to one request, from the demo's history. */
export function respond(url: string, method: string, now: number): Reply {
  const { pathname, searchParams } = new URL(url, "http://demo.invalid");
  const answer =
    method !== "GET"
      ? notInDemo("Changing anything")
      : isRead(pathname)
        ? reads[pathname](searchParams, now)
        : refuse(404, "This part of Mash is not in the demo.");
  return answer instanceof Refusal
    ? { status: answer.status, body: { error: { message: answer.message } } }
    : { status: 200, body: answer };
}

/** The demo's federated search: its one search, as a single finished update. */
function stream(params: URLSearchParams, now: number): Reply {
  const found = search(params, now);
  return found instanceof Refusal
    ? { status: found.status, body: { error: { message: found.message } } }
    : { status: 200, body: streamed(found, params, localMachine) };
}

/** Installed by the demo's entry point in place of requests to `mash dash`. */
export const transport: Transport = (path, init) => {
  const url = new URL(path, "http://demo.invalid");
  const answer =
    init.method === "POST" && url.pathname.startsWith("/api/insights/")
      ? insightDemo(
          url.pathname,
          typeof init.body === "string" ? JSON.parse(init.body) : null,
          Date.now(),
        )
      : url.pathname === "/api/search/stream" && (init.method ?? "GET") === "GET"
        ? stream(url.searchParams, Date.now())
        : respond(path, init.method ?? "GET", Date.now());
  return Promise.resolve(
    new Response(JSON.stringify(answer.body), {
      status: answer.status,
      headers: { "Content-Type": "application/json" },
    }),
  );
};
