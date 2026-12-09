// The monthly reflection ("Your month"): what `GET /api/insights/reflection`
// answers with, read and checked once here.
//
// PENDING CONTRACT: the route is being built beside this page. These types
// follow the data contract in the reflection design (ReflectionContext,
// ReflectionWriteup and the route's `{ context, writeup, writeup_state }`).
// When the server's generated contract (`contract.ts`) gains the route, these
// shapes must match its schemas field for field, and the demo must answer it
// through `reads` in src/demo/backend.ts instead of its own interception.

import { insightRequest, list, object, text } from "./insights";
import type { Period } from "./reflectionPeriod";

export interface ChatRef {
  readonly source_id: string;
  readonly chat_id: string;
}
export interface Evidence extends ChatRef {
  readonly message_id: string;
  readonly quote: string;
}
export interface ReflectionChat {
  readonly ref: ChatRef;
  readonly title: string;
  readonly repository: string | null;
  readonly agent: string;
  readonly machine: string;
  readonly prompts: number;
}
export interface Share {
  readonly name: string;
  readonly share: number;
}
export interface ReflectionContext {
  readonly period: { readonly start: string; readonly end: string; readonly time_zone: string };
  readonly source_revision: string;
  readonly read: {
    readonly chats: number;
    readonly agents: readonly string[];
    readonly machines: readonly string[];
  };
  readonly numbers: {
    /** Lower-case English weekday, or null when nothing happened. */
    readonly busiest_weekday: string | null;
    readonly peak_hour: number | null;
    readonly days_active: number;
    readonly days_in_period: number;
    readonly prompts: number;
  };
  readonly repositories: readonly (Share & { readonly chats: number })[];
  readonly agents: readonly Share[];
  readonly machines: readonly Share[];
  readonly chats: readonly ReflectionChat[];
}
export type SuggestionAction =
  | { readonly kind: "memory"; readonly statement: string }
  | { readonly kind: "skill"; readonly name: string; readonly body: string }
  | { readonly kind: "agents_md"; readonly path: string; readonly diff: string };
export interface Observation {
  readonly title: string;
  readonly detail: string;
  readonly evidence: readonly Evidence[];
}
export interface ReflectionWriteup {
  readonly generated_by: {
    readonly via: "agent" | "mashy";
    readonly agent: string | null;
    readonly model: string | null;
  };
  readonly generated_at: string;
  readonly headline: string;
  readonly summary: string;
  readonly topics: readonly {
    readonly name: string;
    readonly description: string;
    readonly chats: readonly ChatRef[];
  }[];
  readonly observations: readonly Observation[];
  readonly suggestion: (Observation & { readonly actions: readonly SuggestionAction[] }) | null;
  readonly questions: readonly { readonly text: string; readonly prompt: string }[];
  readonly time_pattern: string | null;
}
type WriteupState = "none" | "current" | "stale";
export interface Reflection {
  readonly context: ReflectionContext;
  readonly writeup: ReflectionWriteup | null;
  readonly state: WriteupState;
}

function count(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0)
    throw new Error("Mash returned an invalid reflection count.");
  return value;
}
function fraction(value: unknown): number {
  if (typeof value !== "number" || !(value >= 0 && value <= 1))
    throw new Error("Mash returned an invalid reflection share.");
  return value;
}
function maybe<T>(value: unknown, read: (value: unknown) => T): T | null {
  return value === null || value === undefined ? null : read(value);
}
function ref(value: unknown): ChatRef {
  const row = object(value);
  return { source_id: text(row.source_id), chat_id: text(row.chat_id) };
}
function evidence(value: unknown): Evidence {
  const row = object(value);
  return { ...ref(row), message_id: text(row.message_id), quote: text(row.quote) };
}
function share(key: string): (value: unknown) => Share {
  return (value) => {
    const row = object(value);
    return { name: text(row[key]), share: fraction(row.share) };
  };
}
function observation(value: unknown): Observation {
  const row = object(value);
  return {
    title: text(row.title),
    detail: text(row.detail),
    evidence: list(row.evidence).map(evidence),
  };
}
function action(value: unknown): SuggestionAction {
  const row = object(value);
  if (row.kind === "memory") return { kind: "memory", statement: text(row.statement) };
  if (row.kind === "skill") return { kind: "skill", name: text(row.name), body: text(row.body) };
  if (row.kind === "agents_md")
    return { kind: "agents_md", path: text(row.path), diff: text(row.diff) };
  throw new Error("Mash returned an unknown reflection action.");
}

function parseContext(value: unknown): ReflectionContext {
  const row = object(value);
  if (row.kind !== "reflection_context" || row.format_version !== 1)
    throw new Error("This reflection needs a newer dashboard.");
  const period = object(row.period);
  const read = object(row.read);
  const numbers = object(row.numbers);
  const hour = maybe(numbers.peak_hour, count);
  if (hour !== null && hour > 23) throw new Error("Mash returned an invalid peak hour.");
  return {
    period: {
      start: text(period.start),
      end: text(period.end),
      time_zone: text(period.time_zone),
    },
    source_revision: text(row.source_revision),
    read: {
      chats: count(read.chats),
      agents: list(read.agents).map(text),
      machines: list(read.machines).map(text),
    },
    numbers: {
      busiest_weekday: maybe(numbers.busiest_weekday, text),
      peak_hour: hour,
      days_active: count(numbers.days_active),
      days_in_period: count(numbers.days_in_period),
      prompts: count(numbers.prompts),
    },
    repositories: list(row.repositories).map((value) => ({
      ...share("name")(value),
      chats: count(object(value).chats),
    })),
    agents: list(row.agents).map(share("agent")),
    machines: list(row.machines).map(share("node")),
    chats: list(row.chats).map((value) => {
      const chat = object(value);
      return {
        ref: ref(chat.ref),
        title: text(chat.title),
        repository: maybe(chat.repository, text),
        agent: text(chat.agent),
        machine: text(chat.machine),
        prompts: count(chat.prompts),
      };
    }),
  };
}

function parseWriteup(value: unknown): ReflectionWriteup {
  const row = object(value);
  if (row.kind !== "reflection" || row.format_version !== 1)
    throw new Error("This reflection needs a newer dashboard.");
  const by = object(row.generated_by);
  if (by.via !== "agent" && by.via !== "mashy")
    throw new Error("Mash returned an unknown reflection writer.");
  const suggestion = maybe(row.suggestion, (value) => ({
    ...observation(value),
    actions: list(object(value).actions).map(action),
  }));
  return {
    generated_by: { via: by.via, agent: maybe(by.agent, text), model: maybe(by.model, text) },
    generated_at: text(row.generated_at),
    headline: text(row.headline),
    summary: text(row.summary),
    topics: list(row.topics).map((value) => {
      const topic = object(value);
      return {
        name: text(topic.name),
        description: text(topic.description),
        chats: list(topic.chats).map(ref),
      };
    }),
    observations: list(row.observations).map(observation),
    suggestion,
    questions: list(row.questions).map((value) => {
      const question = object(value);
      return { text: text(question.text), prompt: text(question.prompt) };
    }),
    time_pattern: maybe(row.time_pattern, text),
  };
}

export function parseReflection(value: unknown): Reflection {
  const row = object(value);
  const state = row.writeup_state;
  if (state !== "none" && state !== "current" && state !== "stale")
    throw new Error("Mash returned an unknown reflection state.");
  const writeup = maybe(row.writeup, parseWriteup);
  if (state === "current" && !writeup)
    throw new Error("Mash said the reflection is written but sent none.");
  return { context: parseContext(row.context), writeup: state === "none" ? null : writeup, state };
}

function periodQuery(period: Period): string {
  return new URLSearchParams({
    start: period.start,
    end: period.end,
    tz: period.timeZone,
  }).toString();
}

/** The reflection for a period, as the server has it now. */
export const reflectionOptions = (period: Period) => ({
  queryKey: ["insights", "reflection", period.start, period.end, period.timeZone],
  queryFn: async ({ signal }: { signal: AbortSignal }) =>
    parseReflection(await insightRequest(`reflection?${periodQuery(period)}`, signal)),
  retry: false,
});

/**
 * Asks Mashy to write the period's reflection, once. PENDING: the route is
 * not served yet; a server without it answers 404, which is said plainly.
 */
export async function generateReflection(period: Period, signal: AbortSignal): Promise<Reflection> {
  try {
    return parseReflection(
      await insightRequest("reflection/generate", signal, {
        start: period.start,
        end: period.end,
        tz: period.timeZone,
      }),
    );
  } catch (error) {
    if (error instanceof Error && /\b404\b|not found/i.test(error.message))
      throw new Error(
        "This Mash cannot have Mashy write a reflection yet. Write it with Claude Code or Codex instead.",
        { cause: error },
      );
    throw error;
  }
}

/** The context's chat a reference names, for its machine and title. */
export function findChat(context: ReflectionContext, target: ChatRef): ReflectionChat | undefined {
  return context.chats.find(
    (chat) => chat.ref.chat_id === target.chat_id && chat.ref.source_id === target.source_id,
  );
}

export interface Topic {
  readonly name: string;
  readonly description: string;
  readonly share: number;
  readonly repository: string | null;
}

/**
 * The writeup's topics with their share of the period's chats and the
 * repository most of their chats are in, if most are in one. Mash counts;
 * the model only names.
 */
export function topicShares(context: ReflectionContext, writeup: ReflectionWriteup): Topic[] {
  const total = context.read.chats;
  return writeup.topics.map((topic) => {
    const chats = topic.chats.flatMap((ref) => findChat(context, ref) ?? []);
    const repositories = new Map<string, number>();
    for (const chat of chats)
      if (chat.repository)
        repositories.set(chat.repository, (repositories.get(chat.repository) ?? 0) + 1);
    const top = [...repositories].sort((a, b) => b[1] - a[1])[0];
    return {
      name: topic.name,
      description: topic.description,
      share: total ? chats.length / total : 0,
      // A tag only when most of the topic's chats share one repository.
      repository: top && top[1] * 2 > chats.length ? top[0] : null,
    };
  });
}
