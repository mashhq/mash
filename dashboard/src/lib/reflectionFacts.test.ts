import { describe, expect, it } from "vitest";
import type { InsightResult } from "./insights";
import { factsRequest, hourLabel, percent, resultFacts, topShares } from "./reflectionFacts";
import { defaultPeriod, periodChoices } from "./reflectionPeriod";

const period = defaultPeriod(periodChoices(Date.UTC(2026, 11, 9), "UTC"));
function result(rows: InsightResult["rows"]): InsightResult {
  return {
    columns: ["day", "agent", "machine", "project", "prompts"].map((name) => ({
      name,
      type: name === "prompts" ? "BIGINT" : "VARCHAR",
    })),
    rows,
    truncated: false,
    warnings: [],
    visualization: null,
    provenance: {
      source_revision: "1",
      sources: [],
      sql: "",
      parameters: {},
      executed_at: "2026-12-09T00:00:00Z",
    },
  };
}

describe("facts without the runtime", () => {
  it("joins aliases by key and keeps identically named projects separate", () => {
    const data = result([
      ["2026-11-03", "codex", "laptop", "/old", 3, "repo/a", "Research"],
      ["2026-11-03", "codex", "laptop", "/new", 2, "repo/a", "Research"],
      ["2026-11-03", "codex", "laptop", "/other", 5, "repo/b", "Research"],
    ]);
    const facts = resultFacts(
      {
        ...data,
        columns: [
          ...data.columns,
          { name: "project_key", type: "TEXT" },
          { name: "project_name", type: "TEXT" },
        ],
      },
      period,
    );
    expect(facts.repositories).toEqual([
      { name: "Research (repo/a)", share: 0.5 },
      { name: "Research (repo/b)", share: 0.5 },
    ]);
    expect(factsRequest(period).group_by).toContain("project_key");
  });
  it("asks for prompts by local day, agent, machine and project in the period", () => {
    const request = factsRequest(period);
    expect(request.selection).toEqual({
      start: Date.parse("2026-11-01T00:00:00Z"),
      end: Date.parse("2026-12-01T00:00:00Z"),
    });
    expect(request.group_by?.[0]).toMatchObject({ kind: "time", bucket: "day", timezone: "UTC" });
  });

  it("counts days, the busiest weekday and shares by prompts", () => {
    const facts = resultFacts(
      result([
        ["2026-11-03", "codex", "laptop", "/home/sam/code/billing-service", 30],
        ["2026-11-10", "claude-code", "workstation", "/home/sam/code/storefront", 50],
        ["2026-11-06", "codex", "laptop", null, 20],
        ["2026-11-07", "codex", "laptop", "/home/sam/code/storefront", 0],
      ]),
      period,
    );
    expect(facts).toMatchObject({
      busiestWeekday: "tuesday",
      peakHour: null,
      daysActive: 3,
      daysInPeriod: 30,
      prompts: 100,
    });
    expect(facts.repositories).toEqual([
      { name: "storefront", share: 0.5 },
      { name: "billing-service", share: 0.3 },
    ]);
    expect(facts.agents).toEqual([
      { name: "claude-code", share: 0.5 },
      { name: "codex", share: 0.5 },
    ]);
  });

  it("says nothing happened in an empty month", () => {
    expect(resultFacts(result([]), period)).toMatchObject({
      busiestWeekday: null,
      daysActive: 0,
      prompts: 0,
    });
  });
});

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
