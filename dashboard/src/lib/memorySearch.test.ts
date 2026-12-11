import { describe, expect, it } from "vitest";
import { chatKey, current, savedByChat, shownQuote, why } from "./memorySearch";
import type { Evidence, NativeRecord, Revision } from "./records";

function evidence(chatId: string, quote: string): Evidence {
  return { chatId, messageId: `${chatId}-1`, quote, purpose: "endorsement", sourceRole: "user" };
}
function revision(change: Partial<Revision> = {}): Revision {
  return {
    revision: 1,
    statement: "Exports run as background jobs",
    rationale: "",
    review: "established",
    recordedBy: "test",
    recordedAt: 0,
    effectiveAt: null,
    details: {
      kind: "decision",
      state: "accepted",
      decidedBy: "user",
      alternatives: [],
      consequences: [],
    },
    evidence: [evidence("first", "agreed"), evidence("second", "use a postgres queue")],
    evidenceCurrent: true,
    confirmations: 0,
    ...change,
  };
}
function record(id: string, node: string, change: Partial<Revision> = {}): NativeRecord {
  return {
    id,
    owner: "sam",
    node,
    scope: { kind: "personal" },
    currentRevision: 1,
    revisions: [revision(change)],
    conflicted: false,
    links: [],
    nextBeforeRevision: null,
    nextLinkOffset: null,
    validFrom: null,
    validUntil: null,
    reviews: [],
    agent: null,
    icon: null,
  };
}

describe("memory on the search page", () => {
  it("says where a memory matched", () => {
    expect(why(["statement"])).toBe("Matched in the statement");
    expect(why(["statement", "quote"])).toBe("Matched in the statement and a quoted message");
    expect(why(["statement", "rationale", "quote"])).toBe(
      "Matched in the statement, the reason and a quoted message",
    );
    // A service that does not say leaves the line out.
    expect(why([])).toBe("");
  });

  it("shows the quote that holds the query's words when a quote matched", () => {
    const found = revision();
    expect(shownQuote(found, ["quote"], "postgres")?.chatId).toBe("second");
    // Matched elsewhere, or by a word no quote shows: the first it cites.
    expect(shownQuote(found, ["statement"], "postgres")?.chatId).toBe("first");
    expect(shownQuote(found, ["quote"], "absent")?.chatId).toBe("first");
    expect(shownQuote(revision({ evidence: [] }), ["quote"], "postgres")).toBeUndefined();
  });

  it("lists the memories in force by the chats they cite, on their machine", () => {
    const live = record("live", "laptop");
    const elsewhere = record("elsewhere", "desktop");
    const replaced = record("replaced", "laptop", {
      details: { kind: "preference", state: "superseded", conditions: [] },
    });
    const twice = record("twice", "laptop", {
      evidence: [evidence("first", "one"), evidence("first", "two")],
    });
    const saved = savedByChat([live, elsewhere, replaced, twice]);
    expect(saved.get(chatKey("laptop", "first"))?.map((found) => found.id)).toEqual([
      "live",
      "twice",
    ]);
    expect(saved.get(chatKey("laptop", "second"))?.map((found) => found.id)).toEqual(["live"]);
    expect(saved.get(chatKey("desktop", "first"))?.map((found) => found.id)).toEqual(["elsewhere"]);
    expect(saved.has(chatKey("server", "first"))).toBe(false);
    expect(current({ ...live, currentRevision: 2 })).toBeUndefined();
  });
});
