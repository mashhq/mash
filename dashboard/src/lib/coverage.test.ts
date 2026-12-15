import { describe, expect, it } from "vitest";
import { citedChats, coverageNote, parseCoverage, sectionMethod } from "./coverage";

describe("coverage", () => {
  it("says nothing when every chat is current and one line when some are not", () => {
    const complete = parseCoverage([{ field: "sessions", chats: 3, current: 3 }]);
    expect(coverageNote(complete)).toBeNull();
    expect(coverageNote(undefined)).toBeNull();
    const partial = parseCoverage([
      { field: "sessions", chats: 1650, current: 1480, stale: 20, missing: 150 },
      { field: "programs", chats: 1650, current: 1600, missing: 50 },
    ]);
    const note = coverageNote(partial);
    expect(note?.line).toBe(
      `Covers ${(1480).toLocaleString()} of ${(1650).toLocaleString()} chats`,
    );
    expect(note?.details).toHaveLength(2);
    expect(note?.details[0]).toContain("made by an older rule");
    expect(note?.details[1]).toContain("Programs");
    expect(note?.derived).toBe(true);
    const annotated = coverageNote(
      parseCoverage([{ field: "annotations", chats: 10, current: 4, missing: 6 }]),
    );
    expect(annotated?.details[0]).toContain("6 not annotated");
    expect(annotated?.derived).toBe(false);
  });

  it("refuses counts that are not whole numbers", () => {
    expect(() => parseCoverage([{ field: "sessions", chats: -1, current: 0 }])).toThrow();
    expect(() => parseCoverage({})).toThrow();
  });

  it("names how each section was made and counts the chats a written one cites", () => {
    expect(sectionMethod("chat_map")).toBe("clustered");
    expect(sectionMethod("numbers")).toBe("counted");
    expect(sectionMethod("friction")).toBe("written");
    const content = {
      kind: "friction",
      frictions: [
        { evidence: [{ source_id: "s", chat_id: "a", message_id: "m1" }] },
        {
          evidence: [
            { source_id: "s", chat_id: "a", message_id: "m2" },
            { source_id: "s", chat_id: "b", message_id: "m3" },
          ],
        },
      ],
    };
    expect(citedChats(content)).toBe(2);
    expect(citedChats({ kind: "questions", questions: [] })).toBe(0);
  });
});
