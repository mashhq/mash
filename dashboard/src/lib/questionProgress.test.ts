import { describe, expect, it } from "vitest";
import { parseQuestionProgress } from "./questionProgress";

describe("question progress", () => {
  it("accepts bounded activity without executable steps or provisional text", () => {
    expect(parseQuestionProgress({ phase: "looking", lookups: 2 })).toEqual({
      phase: "looking",
      lookups: 2,
    });
    expect(parseQuestionProgress({ phase: "answering", lookups: 0 })).toEqual({
      phase: "answering",
      lookups: 0,
    });
  });
  it("rejects malformed or out-of-bound activity", () => {
    for (const value of [
      null,
      [],
      {},
      { phase: "planning", lookups: 0 },
      { phase: "looking", lookups: -1 },
      { phase: "looking", lookups: 13 },
      { phase: "looking", lookups: 1.5 },
      { phase: "looking", lookups: "2" },
    ])
      expect(parseQuestionProgress(value)).toBeUndefined();
  });
});
