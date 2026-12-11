import { describe, expect, it } from "vitest";
import { colouredFor } from "./codeField";
import { highlight } from "./highlighter";

describe("a code field's colours", () => {
  it("follow the text typed, and are dropped while they are for older text", async () => {
    const first = "SELECT 1";
    const coloured = { source: first, tokens: await highlight(first, "sql") };
    const lines = colouredFor(coloured, first);
    expect(lines?.flat().some((token) => token.color === "var(--code-keyword)")).toBe(true);
    expect(colouredFor(coloured, `${first},`)).toBeUndefined();
    const typed = `${first}, 'two'`;
    const again = { source: typed, tokens: await highlight(typed, "sql") };
    expect(
      colouredFor(again, typed)
        ?.flat()
        .some((token) => token.color === "var(--code-string)"),
    ).toBe(true);
  });

  it("colour JSON parameters", async () => {
    const text = '{"from": "2026-11-01", "limit": 5}';
    const lines = colouredFor({ source: text, tokens: await highlight(text, "json") }, text);
    expect(
      lines
        ?.flat()
        .map((token) => token.content)
        .join(""),
    ).toBe(text);
    expect(lines?.flat().some((token) => token.color === "var(--code-literal)")).toBe(true);
  });

  it("draw nothing coloured before Shiki answers", () => {
    expect(colouredFor(undefined, "SELECT 1")).toBeUndefined();
  });
});
