// Answers dashboard requests from demo history, validated by the real API parsers in tests.

import { providerOf } from "../lib/agents";
import type { Answer, ReadPath, Sent } from "../lib/routes";
import type { Transport } from "../lib/transport";
import { demoFind, demoNeighbourhood } from "./graph";
import { chats, localMachine } from "./history";
import { insightDemo, insightReads } from "./insights";
import { record, recordList, recordQueue, review } from "./memory";
import { recordReads } from "./memoryInsights";
import { changeProject, chatProject, projectsAnswer } from "./projects";
import { records } from "./records";
import { demoReferences, matches } from "./references";
import { demoTimeZone, reflectionDemo } from "./reflection";
import { messageMatcher, searchSnippet, terms } from "./search";
import { firstRun, machine, server, settings, status } from "./system";
import tools from "./tools.json";
import type { DemoChat, DemoMessage } from "./writing";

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
    provider: providerOf(chat.agent),
    node_id: chat.machine,
    title: chat.title,
    project: chat.project,
    repository: chat.repository || null,
    ...chatProject(chat),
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
  const choices = list(params, "agent");
  const machines = list(params, "machine");
  const projects = list(params, "project");
  const days = params.get("days");
  const since = days === null ? 0 : now - Number(days) * DAY;
  const results = chats
    .filter(
      (chat) =>
        (!agents.length || agents.includes(chat.agent)) &&
        (!choices.length || choices.includes(chat.agent)) &&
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
    shared: true,
    unit: "chats",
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

/** Every demo chat that touched one reference, oldest first, as `mash dash` pages them. */
function touching(params: URLSearchParams, now: number): Answer<"/api/reference"> {
  const [kind, key] = [params.get("kind") ?? "", params.get("key") ?? ""];
  const offset = Number(params.get("offset") ?? 0);
  const found = chats
    .flatMap((chat) => {
      const references = demoReferences(chat).filter((row) => matches(row, kind, key));
      return references.length ? [{ ...row(chat, now), references }] : [];
    })
    .sort((a, b) => (a.created_at ?? 0) - (b.created_at ?? 0));
  const page = found.slice(offset, offset + 100);
  return { chats: page, next_offset: offset + 100 < found.length ? offset + 100 : null };
}

type Read<P extends ReadPath> = (params: URLSearchParams, now: number) => Answer<P> | Refusal;

// Every contracted read route must have a typed demo answer or refusal.
const reads: { readonly [P in ReadPath]: Read<P> } = {
  ...insightReads,
  "/api/projects": (_params, now) => projectsAnswer(now),
  "/api/insights/reflection": (params, now) => {
    const [start, end, time_zone] = ["start", "end", "tz"].map((key) => params.get(key));
    return start && end && time_zone
      ? reflectionDemo({ start, end, time_zone }, now)
      : refuse(400, "Choose a period for the reflection.");
  },
  "/api/insights/time-zone": () => ({ time_zone: demoTimeZone, source: "configured" }),
  "/api/insights/builder/catalog": () =>
    refuse(403, "Builder catalog discovery is available in an installed Mash instance."),
  "/api/health": () => ({ build: tools.build_revision }),
  "/api/assistant": () => ({ enabled: false, model: null }), // the demo has no model to ask
  "/api/assistant/models": () => refuse(404, "No assistant is configured in the demo."),
  "/api/chats": (_, now) => ({
    local_node: localMachine,
    truncated: false,
    chats: chats.map((chat) => row(chat, now)),
  }),
  "/api/search": search,
  "/api/chat": transcript,
  "/api/view": view,
  // Demo chats are all shorter than the twelve turns chapters need.
  "/api/chapters": (params) =>
    chatOf(params.get("id"))
      ? { chat_id: params.get("id") ?? "", unit: "turns", basis: "similarity", chapters: [] }
      : refuse(404, "That chat is not in the demo's history."),
  "/api/references": (params) => {
    const chat = chatOf(params.get("id"));
    return chat
      ? { chat_id: chat.id, references: demoReferences(chat) }
      : refuse(404, "That chat is not in the demo's history.");
  },
  "/api/reference": (params, now) => touching(params, now),
  "/api/graph/neighbourhood": (params, now) => demoNeighbourhood(params, now),
  "/api/graph/find": (params, now) => demoFind(params, now),
  // The demo has no model service, so nothing is annotated or offered.
  "/api/annotations/run": () => ({ enabled: false }),
  "/api/annotations/background": () => ({
    state: "off",
    annotator_version: 2,
    idle_minutes: 0,
    sending: [],
    ready: 0,
    active: 0,
    exclusions: [],
  }),
  "/api/annotations/chat": (params) =>
    chatOf(params.get("id"))
      ? { chat_id: params.get("id") ?? "" }
      : refuse(404, "That chat is not in the demo's history."),
  "/api/topics": () => ({
    status: { phrases: 0, unplaced: 0, rebuild: false },
    topics: [],
    subject_status: { phrases: 0, unplaced: 0, rebuild: false },
    subjects: [],
  }),
  "/api/open-in": () => ({ link: null }), // the demo opens no agent apps
  "/api/server": (_, now) => server(now),
  "/api/server/admin": () => refuse(403, "Server administration is read-only in the demo."),
  "/api/server/admin/connections": () =>
    refuse(403, "Server administration is read-only in the demo."),
  "/api/records": recordList,
  "/api/records/queue": recordQueue,
  "/api/record": (params, now) => {
    const entry = records.find((candidate) => candidate.id === params.get("id"));
    // A memory's page says how often agents asked for it.
    return entry
      ? { ...record(entry, now), reads: recordReads(entry, now) }
      : refuse(404, "That memory is not in the demo.");
  },
  "/api/status": status,
  "/api/console/tools": () => tools,
  "/api/console/call": () => notInDemo("Running tools"),
  "/api/services/access": () => ({ authentication_required: false, local_node: localMachine }),
  "/api/services": (_, now) => ({ machines: [machine(now)] }),
  "/api/services/local": (_, now) => machine(now),
  "/api/services/settings": settings,
  "/api/services/connector-packages": () => ({ editable: false, packages: [], rejected: [] }),
  "/api/projects/choices": () => ({ pinned: [], hidden: [], editable: false }), // the demo changes nothing
  "/api/services/setup": firstRun,
  "/api/services/operations": () => [],
  "/api/services/log": () => refuse(404, "No configured log source for this service"),
  "/api/services/installation": () => ({
    build: tools.build_revision,
    // Both agents are ready. Codex's hook approval is recorded where only
    // Codex can verify it, which is expected and nothing to act on.
    agents: (["claude-code", "codex"] as const).map((name) => ({
      agent: name,
      expected: true,
      connected: true,
      steps: [
        ...(["mcp", "plugin", "skill", "hooks"] as const).map((component) => ({
          component,
          state: "present" as const,
          message: "Installed and readable.",
          remediation: null,
        })),
        ...(name === "codex"
          ? [
              {
                component: "hook_trust" as const,
                state: "unverified" as const,
                message:
                  "Codex hook trust record exists; only Codex can verify its hash against the effective hook definition.",
                remediation: "Open /hooks in Codex, review and trust the current Mash hooks.",
              },
            ]
          : []),
      ],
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

/** A review of a demo memory changes this page only; nothing is kept. */
function reviewed(sent: Sent<"/api/records/review">): Reply {
  const receipt = review(sent, Date.now());
  return receipt
    ? { status: 200, body: receipt }
    : {
        status: 409,
        body: { error: { message: "What needs you changed since this page read it." } },
      };
}

/** A project change or move changes this page only; nothing is kept. */
function projectChanged(sent: Sent<"/api/projects/change">): Reply {
  const answer = changeProject(sent);
  return typeof answer === "string"
    ? { status: 409, body: { error: { message: answer } } }
    : { status: 200, body: answer };
}

/** Installed by the demo's entry point in place of requests to `mash dash`. */
export const transport: Transport = (path, init) => {
  const url = new URL(path, "http://demo.invalid");
  const sent = typeof init.body === "string" ? JSON.parse(init.body) : null;
  const streaming =
    init.method === "POST" && url.pathname === "/api/insights/documents/question/stream";
  const answer =
    init.method === "POST" && url.pathname === "/api/records/review"
      ? reviewed(sent)
      : init.method === "POST" && url.pathname === "/api/projects/change"
        ? projectChanged(sent)
        : init.method === "POST" && url.pathname.startsWith("/api/insights/")
          ? insightDemo(
              streaming ? "/api/insights/documents/question" : url.pathname,
              sent,
              Date.now(),
            )
          : respond(path, init.method ?? "GET", Date.now());
  return Promise.resolve(
    new Response(
      streaming && answer.status === 200
        ? `data: ${JSON.stringify({ type: "done", answered: answer.body })}\n\n`
        : JSON.stringify(answer.body),
      {
        status: answer.status,
        headers: {
          "Content-Type":
            streaming && answer.status === 200 ? "text/event-stream" : "application/json",
        },
      },
    ),
  );
};
