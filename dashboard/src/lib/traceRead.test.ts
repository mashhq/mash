import { expect, it } from "vitest";
import { parseAnswer } from "./traceRead";

it("reads the table an analytical answer carries and nothing else", () => {
  const answer = parseAnswer({
    columns: [
      { name: "id", type: "TEXT" },
      { name: "n", type: "INT8" },
    ],
    rows: [
      ["a", 1],
      ["b", null],
    ],
    truncated: true,
    warnings: ["ignored here"],
    vega_lite: { also: "ignored" },
  });
  expect(answer).toEqual({
    columns: [{ name: "id" }, { name: "n" }],
    rows: [
      ["a", 1],
      ["b", null],
    ],
    truncated: true,
  });
});

it("refuses an answer that is not a table", () => {
  expect(() => parseAnswer({ columns: [{ name: "id" }], rows: [["a", "extra"]] })).toThrow(
    "mismatched columns",
  );
  expect(() => parseAnswer({ columns: [{ name: "id" }], rows: [[{ nested: true }]] })).toThrow();
  expect(() => parseAnswer({ rows: [] })).toThrow();
  expect(() => parseAnswer(null)).toThrow();
});
