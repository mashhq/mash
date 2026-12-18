import { describe, expect, it } from "vitest";
import { hourLabel, percent, topShares } from "./reflectionFacts";

describe("labels", () => {
  it("reads hours and shares plainly", () => {
    expect([0, 9, 12, 16].map(hourLabel)).toEqual(["12 AM", "9 AM", "12 PM", "4 PM"]);
    expect([0, 0.004, 0.52].map(percent)).toEqual(["0%", "<1%", "52%"]);
  });
});

describe("long share lists", () => {
  const twelve = Array.from({ length: 12 }, (_, index) => ({
    name: `repo-${String(index).padStart(2, "0")}`,
    share: index < 6 ? 0.15 - index * 0.01 : 0.005,
  }));

  it("show the six largest and fold the rest into Other", () => {
    const shown = topShares([...twelve].reverse());
    expect(shown.map((item) => item.name)).toEqual([
      "repo-00",
      "repo-01",
      "repo-02",
      "repo-03",
      "repo-04",
      "repo-05",
      "Other",
    ]);
    expect(shown.at(-1)?.folded).toBe(6);
    expect(shown.at(-1)?.share).toBeCloseTo(0.03);
  });

  it("show a short list whole, and never fold a single row", () => {
    expect(topShares(twelve.slice(0, 6)).every((item) => item.folded === 0)).toBe(true);
    expect(topShares(twelve.slice(0, 7))).toHaveLength(7);
    expect(topShares(twelve.slice(0, 7)).some((item) => item.name === "Other")).toBe(false);
    expect(topShares(twelve.slice(0, 8)).at(-1)).toMatchObject({ name: "Other", folded: 2 });
  });
});
