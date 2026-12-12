import { describe, expect, it } from "vitest";
import { chapterAt, chapterPlace, parseChapters } from "./chapters";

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

  it("finds the chapter holding a message", () => {
    expect(chapterAt(answer.chapters, 0)).toBe(0);
    expect(chapterAt(answer.chapters, 24)).toBe(1);
    expect(chapterAt(answer.chapters, 31)).toBe(-1);
    expect(chapterAt(answer.chapters, undefined)).toBe(-1);
  });
});
