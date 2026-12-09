import { describe, expect, it } from "vitest";
import type { InsightResult } from "./insights";
import { factsRequest, hourLabel, percent, resultFacts } from "./reflectionFacts";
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
