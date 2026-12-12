// The chapter a search match falls in, as Mash sends it beside the match
// when the service still held the chat's chapters. Search never finds them,
// so most matches have none, and an older Mash sends none at all.
import type { Wire } from "./routes";
import type { MatchedChapter } from "./types";

/** A match's chapter, read leniently: a Mash that sends none, or part of one, shows none. */
export function matchedChapter(chapter: Wire["MatchChapter"] | null | undefined): {
  readonly chapter?: MatchedChapter;
} {
  if (typeof chapter?.number !== "number" || typeof chapter.count !== "number") return {};
  return {
    chapter: {
      number: chapter.number,
      count: chapter.count,
      ...(typeof chapter.started_at === "number" ? { startedMs: chapter.started_at } : {}),
      ...(typeof chapter.title === "string" && chapter.title ? { title: chapter.title } : {}),
    },
  };
}
