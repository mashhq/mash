// A chat's chapters: the places the conversation moved on, as the service
// finds them without a model. They are not a table of contents: about half
// of the places a careful reader would mark are found. A chapter has a name
// only when a model wrote one; otherwise it is shown by where it sits in the
// chat, with the request that opened it quoted beneath.
import { read } from "./api";
import type { Answer } from "./routes";

export interface Chapter {
  /** Its first message, where reading it starts. */
  readonly messageId: string;
  readonly firstOrdinal: number;
  readonly lastOrdinal: number;
  readonly messages: number;
  readonly turns?: number;
  readonly startedMs?: number;
  /** What the person asked at its start, masked and cut short: a quote. */
  readonly opening?: string;
  /** A name a model wrote, when the person asked for one. */
  readonly title?: string;
}

export interface ChatChapters {
  /** What the chapters divide: the person's turns, or one long agent run's messages. */
  readonly unit: "turns" | "messages";
  readonly chapters: readonly Chapter[];
}

export function parseChapters(body: Answer<"/api/chapters">): ChatChapters {
  return {
    unit: body.unit,
    chapters: (body.chapters ?? []).map((chapter) => ({
      messageId: chapter.message_id,
      firstOrdinal: chapter.first_ordinal,
      lastOrdinal: chapter.last_ordinal,
      messages: chapter.messages,
      ...(typeof chapter.turns === "number" ? { turns: chapter.turns } : {}),
      ...(typeof chapter.started_at === "number" ? { startedMs: chapter.started_at } : {}),
      ...(chapter.opening ? { opening: chapter.opening } : {}),
      ...(chapter.title ? { title: chapter.title } : {}),
    })),
  };
}

export async function chatChapters(
  id: string,
  node: string,
  signal: AbortSignal,
): Promise<ChatChapters> {
  return parseChapters(await read("/api/chapters", new URLSearchParams({ id, node }), signal));
}

const plural = (count: number, noun: string): string =>
  `${count.toLocaleString()} ${noun}${count === 1 ? "" : "s"}`;

/**
 * Where a chapter sits: "Dec 9, 14:20 · 12 turns" in the home time zone, or
 * for one long agent run "Part 2 · 14 messages".
 */
export function chapterPlace(
  chapter: Chapter,
  index: number,
  unit: ChatChapters["unit"],
  timeZone: string | undefined,
): string {
  if (unit === "messages") return `Part ${index + 1} · ${plural(chapter.messages, "message")}`;
  const size =
    chapter.turns === undefined
      ? plural(chapter.messages, "message")
      : plural(chapter.turns, "turn");
  if (chapter.startedMs === undefined) return `Part ${index + 1} · ${size}`;
  const when = new Intl.DateTimeFormat("en-US", {
    ...(timeZone ? { timeZone } : {}),
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).format(chapter.startedMs);
  return `${when} · ${size}`;
}

/** The chapter holding the message at `ordinal`, by its index; -1 when none does. */
export function chapterAt(chapters: readonly Chapter[], ordinal: number | undefined): number {
  if (ordinal === undefined) return -1;
  return chapters.findIndex(
    (chapter) => chapter.firstOrdinal <= ordinal && ordinal <= chapter.lastOrdinal,
  );
}
