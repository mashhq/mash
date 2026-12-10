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

/** How often to read a month again while Mashy writes it: soon, then less often. */
export function pollEvery(writing: Reflection["writing"], now: number): number | false {
  if (writing?.state !== "writing") return false;
  const elapsed = now - Date.parse(writing.started_at);
  return elapsed < 20_000 ? 2_000 : elapsed < 120_000 ? 5_000 : 15_000;
}

/**
 * The home time zone Your month counts months, days and hours in, as the
 * machine's configuration names it; never the browser's, so every device
 * reads the same month.
 */
export const homeTimeZoneOptions = {
  queryKey: ["insights", "time-zone"],
  queryFn: async ({ signal }: { signal: AbortSignal }): Promise<string> =>
    (await read("/api/insights/time-zone", new URLSearchParams(), signal)).time_zone,
  staleTime: Infinity,
  // Read again only once settings have changed it (they invalidate it).
  refetchOnMount: true,
  retry: false,
} as const;

/** The reflection for a period, as the server has it now, read again while it is written. */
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
  refetchInterval: (query: { state: { data: Reflection | undefined } }) =>
    pollEvery(query.state.data?.writing ?? null, Date.now()),
});

const asked = new Set<string>();
const periodKey = (period: Period): string => `${period.start}|${period.end}|${period.timeZone}`;

/**
 * Whether the page should have Mashy write the month without being asked:
 * nothing is written, the month has chats, Mashy is set up, no writing is
 * under way or has failed, and this page has not asked for it already.
 */
export function writesItself(period: Period, reflection: Reflection, mashy: boolean): boolean {
  return (
    reflection.state === "none" &&
    reflection.context.read.chats > 0 &&
    mashy &&
    reflection.writing === null &&
    !asked.has(periodKey(period))
  );
}

/**
 * Asks the server to have Mashy write the month. The page asks once for a
 * month by itself; the reader may ask again after a failure or for a month
 * whose history changed. The server writes a month once at a time, and
 * answers at once with how the writing stands.
 */
export async function writeReflection(period: Period): Promise<NonNullable<Reflection["writing"]>> {
  asked.add(periodKey(period));
  return (await insightRequest("reflection/generate", new AbortController().signal, {
    start: period.start,
    end: period.end,
    tz: period.timeZone,
  })) as NonNullable<Reflection["writing"]>;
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
 * The writeup's topics, largest share first, with the repository most of
 * their chats are in, if most are in one. Mash counts the shares; the model
 * only names.
 */
export function topicsOf(context: ReflectionContext, writeup: ReflectionWriteup): Topic[] {
  const topics = writeup.topics.map((topic) => {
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
  return topics.sort((a, b) => (b.share ?? -1) - (a.share ?? -1));
}
