import { afterEach, describe, expect, it } from "vitest";
import {
  chapterAt,
  chapterPlace,
  matchedChapterLabel,
  parseChapters,
  summarize,
  unsummarized,
} from "./chapters";
import { install } from "./transport";

const answer = parseChapters({
  chat_id: "chat",
  unit: "turns",
  basis: "pauses",
  notice: "pauses alone",
  chapters: [
    {
      message_id: "m0",
      first_ordinal: 0,
      last_ordinal: 23,
      messages: 24,
      turns: 12,
      started_at: Date.UTC(2026, 11, 9, 13, 20),
      boundary: "start",
      opening: "why does sign-out fail",
    },
    {
      message_id: "m24",
      first_ordinal: 24,
      last_ordinal: 30,
      messages: 7,
      turns: 1,
      boundary: "pause",
      title: null,
    },
  ],
});

describe("chapters", () => {
  it("keeps only what the page shows, with no title unless a model wrote one", () => {
    expect(answer.unit).toBe("turns");
    expect(answer.chapters[0]).toMatchObject({
      messageId: "m0",
      opening: "why does sign-out fail",
    });
    expect(answer.chapters[0]).not.toHaveProperty("title");
    expect(answer.chapters[1]).not.toHaveProperty("startedMs");
  });

  it("tells a chapter by its start in the home time zone and its length", () => {
    const [first, second] = answer.chapters;
    if (!first || !second) throw new Error("two chapters");
    expect(chapterPlace(first, 0, "turns", "Europe/Berlin")).toBe("Dec 9, 14:20 · 12 turns");
    expect(chapterPlace(first, 0, "turns", "America/New_York")).toBe("Dec 9, 08:20 · 12 turns");
    expect(chapterPlace(second, 1, "turns", "Europe/Berlin")).toBe("Part 2 · 1 turn");
    expect(chapterPlace(first, 0, "messages", "Europe/Berlin")).toBe("Part 1 · 24 messages");
  });

  it("places a search match by its chapter's start, or by the name Mashy wrote", () => {
    const at = Date.UTC(2026, 11, 9, 13, 20);
    const placed = { number: 3, count: 8, startedMs: at };
    expect(matchedChapterLabel(placed, "Europe/Berlin")).toBe("Dec 9, 14:20 · chapter 3 of 8");
    expect(matchedChapterLabel({ ...placed, title: "Moving the mobile app" }, "UTC")).toBe(
      "Moving the mobile app · chapter 3 of 8",
    );
    expect(matchedChapterLabel({ number: 1, count: 2 }, "UTC")).toBe("Chapter 1 of 2");
  });

  it("finds the chapter holding a message", () => {
    expect(chapterAt(answer.chapters, 0)).toBe(0);
    expect(chapterAt(answer.chapters, 24)).toBe(1);
    expect(chapterAt(answer.chapters, 31)).toBe(-1);
    expect(chapterAt(answer.chapters, undefined)).toBe(-1);
  });
});

describe("summarizing", () => {
  afterEach(() => install((path, init) => fetch(path, init)));
  const named = parseChapters({
    chat_id: "chat",
    unit: "turns",
    basis: "similarity",
    summary: "Fixed sign-out.",
    chapters: [
      {
        message_id: "m0",
        first_ordinal: 0,
        last_ordinal: 9,
        messages: 10,
        boundary: "start",
        title: "Fixing sign-out",
        description: "Found the stale cookie.",
      },
    ],
  });

  it("keeps Mashy's summary, names and lines, and offers Summarize only while something is unnamed", () => {
    expect(named.summary).toBe("Fixed sign-out.");
    expect(named.chapters[0]).toMatchObject({
      title: "Fixing sign-out",
      description: "Found the stale cookie.",
    });
    expect(unsummarized(named)).toBe(false);
    expect(unsummarized(answer)).toBe(true);
    const { summary: _, ...without } = named;
    expect(unsummarized(without)).toBe(true);
    expect(unsummarized({ unit: "turns", chapters: [] })).toBe(false);
  });

  it("sends one request and reports the server's reason when it fails", async () => {
    const sent: string[] = [];
    install(async (path, init) => {
      sent.push(`${init?.method} ${path} ${String(init?.body)}`);
      return Response.json(
        { error: { kind: "configuration", message: "No credits.", retryable: false } },
        { status: 400 },
      );
    });
    await expect(summarize("chat", "laptop")).rejects.toThrow("No credits.");
    expect(sent).toEqual(['POST /api/chapters/summarize {"id":"chat","node":"laptop"}']);
  });
});
