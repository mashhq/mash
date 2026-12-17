import { describe, expect, it } from "vitest";
import { parseEvent } from "./assistant";
import { parseQuestionProgress } from "./questionProgress";

const progress = {
  phase: "writing",
  interpretation: "Demo decisions",
  steps: [{ id: "notes", method: "memory", state: { state: "finished", result: "done" } }],
  parts: [
    {
      text: "Use the demo port.",
      rung: 0,
      figures: [],
      citations: [{ source_id: "e1", chat_id: "demo" }],
    },
  ],
};

describe("question progress", () => {
  it("accepts checked parts and preserves a correction's empty replacement", () => {
    expect(parseQuestionProgress(progress)).toEqual(progress);
    expect(parseQuestionProgress({ ...progress, parts: [] })?.parts).toEqual([]);
    expect(parseQuestionProgress({ ...progress, phase: "failed" })?.parts).toEqual([]);
    expect(parseEvent(JSON.stringify({ type: "question_progress", snapshot: progress }))).toEqual({
      type: "question_progress",
      snapshot: progress,
    });
  });

  it("rejects malformed or ambiguous progress before rendering", () => {
    for (const value of [
      null,
      [],
      {},
      { ...progress, phase: "unknown" },
      { ...progress, interpretation: 5 },
      { ...progress, steps: [...progress.steps, ...progress.steps] },
      {
        ...progress,
        steps: [{ id: "notes", method: "memory", state: { state: "finished", result: "maybe" } }],
      },
      { ...progress, parts: [{ text: "bad" }] },
      { ...progress, parts: Array.from({ length: 9 }, () => progress.parts[0]) },
      { ...progress, parts: [{ ...progress.parts[0], citations: [{ source_id: 4 }] }] },
      { ...progress, parts: [{ ...progress.parts[0], rung: 5 }] },
    ])
      expect(parseQuestionProgress(value)).toBeUndefined();
    expect(() => parseEvent('{"type":"question_progress","snapshot":{}}')).toThrow(
      "invalid question progress",
    );
  });
});
