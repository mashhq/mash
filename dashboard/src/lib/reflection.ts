// The monthly reflection ("Your month"): reading a period's reflection from
// `GET /api/insights/reflection`, whose shapes are the generated contract's,
// and what the page derives from it.
import { parseReflection, type Reflection, read } from "./api";
import { insightRequest } from "./insights";
import type { Period } from "./reflectionPeriod";
import type { Wire } from "./routes";

export type ReflectionContext = Wire["Context"];
export type ReflectionWriteup = Wire["Writeup"];
export type Evidence = Wire["Quote"];
export type Observation = Wire["Observation"];
export type Suggestion = Wire["Suggestion"];
export type SuggestionAction = Wire["Action3"];
type ChatRef = Wire["ChatRef3"];

export interface Share {
  readonly name: string;
  readonly share: number;
}

/** Building a month's context reads its chats in the runtime, which takes a while. */
const READ_TIMEOUT_MS = 120_000;

/** The reflection for a period, as the server has it now. */
export const reflectionOptions = (period: Period) => ({
  queryKey: ["insights", "reflection", period.start, period.end, period.timeZone],
  queryFn: async ({ signal }: { signal: AbortSignal }): Promise<Reflection> =>
    parseReflection(
      await read(
        "/api/insights/reflection",
        new URLSearchParams({ start: period.start, end: period.end, tz: period.timeZone }),
        signal,
        READ_TIMEOUT_MS,
      ),
    ),
  retry: false,
});

/**
 * Asks Mashy to write the period's reflection, once; the page then reads it
 * again. PENDING: the route is not served yet, and a server without it
 * answers 404, which is said plainly.
 */
export async function generateReflection(period: Period, signal: AbortSignal): Promise<void> {
  try {
    await insightRequest("reflection/generate", signal, {
      start: period.start,
      end: period.end,
      tz: period.timeZone,
    });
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
export function findChat(
  context: ReflectionContext,
  target: ChatRef,
): ReflectionContext["chats"][number] | undefined {
  return context.chats.find(
    (chat) => chat.ref.chat_id === target.chat_id && chat.ref.source_id === target.source_id,
  );
}

export interface Topic {
  readonly name: string;
  readonly description: string;
  /** Counted by Mash; null from a writeup saved before Mash counted it. */
  readonly share: number | null;
  readonly repository: string | null;
}

/**
 * The writeup's topics with the repository most of their chats are in, if
 * most are in one. Mash counts the shares; the model only names.
 */
export function topicsOf(context: ReflectionContext, writeup: ReflectionWriteup): Topic[] {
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
      share: topic.share ?? null,
      repository: top && top[1] * 2 > chats.length ? top[0] : null,
    };
  });
}
