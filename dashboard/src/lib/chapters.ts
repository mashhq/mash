// A chat's chapters: the places the conversation moved on, as the service
// finds them without a model. They are not a table of contents: about half
// of the places a careful reader would mark are found. A chapter has a name
// only when a model wrote one; otherwise it is shown by where it sits in the
// chat, with the request that opened it quoted beneath. Mashy names them,
// with a one-line description each and a summary of the chat, only when the
// person presses Summarize on that chat.
import { read } from "./api";
import type { Answer, Changed, Sent, Wire } from "./routes";
import { check } from "./session.svelte";
import { send } from "./transport";
import type { MatchedChapter } from "./types";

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
  /** A name Mashy wrote when the person pressed Summarize. */
  readonly title?: string;
  /** One line on what happened in it, written with its title. */
  readonly description?: string;
}

export interface ChatChapters {
  /** What the chapters divide: the person's turns, or one long agent run's messages. */
  readonly unit: "turns" | "messages";
  /** Mashy's one-paragraph summary, while every chapter is the one it was written for. */
  readonly summary?: string;
  readonly chapters: readonly Chapter[];
}

export function parseChapters(
  body: Answer<"/api/chapters"> | Changed<"/api/chapters/summarize">,
): ChatChapters {
  return {
    unit: body.unit,
    ...(body.summary ? { summary: body.summary } : {}),
    chapters: (body.chapters ?? []).map((chapter) => ({
      messageId: chapter.message_id,
      firstOrdinal: chapter.first_ordinal,
      lastOrdinal: chapter.last_ordinal,
      messages: chapter.messages,
      ...(typeof chapter.turns === "number" ? { turns: chapter.turns } : {}),
      ...(typeof chapter.started_at === "number" ? { startedMs: chapter.started_at } : {}),
      ...(chapter.opening ? { opening: chapter.opening } : {}),
      ...(chapter.title ? { title: chapter.title } : {}),
      ...(chapter.description ? { description: chapter.description } : {}),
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

/** How pressing Summarize stands on a chat. */
export type Summarizing =
  | { readonly state: "idle" }
  | { readonly state: "busy" }
  | { readonly state: "failed"; readonly message: string };

/** Whether pressing Summarize has anything left to write. */
export function unsummarized(chapters: ChatChapters): boolean {
  return (
    chapters.chapters.length > 0 &&
    (chapters.summary === undefined || chapters.chapters.some((chapter) => !chapter.title))
  );
}

/**
 * Have Mashy write the chat's summary and its chapters' names. One request,
 * which the dashboard never repeats by itself; it can take a minute.
 */
export async function summarize(id: string, node: string): Promise<ChatChapters> {
  const body: Sent<"/api/chapters/summarize"> = { id, node };
  const response = await send("/api/chapters/summarize", {
    method: "POST",
    cache: "no-store",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(300_000),
  }).catch(() => {
    throw new Error("Mash did not answer. Nothing was kept; press Summarize to try again.");
  });
  if (!response.ok) {
    if (response.status === 401) void check();
    let detail = `Mashy could not summarize this chat (${response.status}).`;
    try {
      detail = ((await response.json()) as Wire["Failure"]).error.message;
    } catch {
      /* A failure without a reason keeps the plain line. */
    }
    throw new Error(detail);
  }
  return parseChapters((await response.json()) as Changed<"/api/chapters/summarize">);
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
  return `${startTime(chapter.startedMs, timeZone)} · ${size}`;
}

/**
 * Where a search match sits, as one quiet line: "Dec 9, 14:20 · chapter 3 of
 * 8" in the home time zone, or with the name Mashy wrote in place of the time.
 */
export function matchedChapterLabel(chapter: MatchedChapter, timeZone: string | undefined): string {
  const of = `${chapter.number.toLocaleString()} of ${chapter.count.toLocaleString()}`;
  if (chapter.title) return `${chapter.title} · chapter ${of}`;
  if (chapter.startedMs === undefined) return `Chapter ${of}`;
  return `${startTime(chapter.startedMs, timeZone)} · chapter ${of}`;
}

const startTime = (ms: number, timeZone: string | undefined): string =>
  new Intl.DateTimeFormat("en-US", {
    ...(timeZone ? { timeZone } : {}),
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).format(ms);

/** The chapter holding the message at `ordinal`, by its index; -1 when none does. */
export function chapterAt(chapters: readonly Chapter[], ordinal: number | undefined): number {
  if (ordinal === undefined) return -1;
  return chapters.findIndex(
    (chapter) => chapter.firstOrdinal <= ordinal && ordinal <= chapter.lastOrdinal,
  );
}
