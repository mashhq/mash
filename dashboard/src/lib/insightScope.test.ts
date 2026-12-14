import { describe, expect, it } from "vitest";
import distributions from "../stories/insightDistributions.json";
import { parseReport } from "./insightReports";
import { parseHistorySelection } from "./insightScope";
import { parseResult } from "./insights";

const scope = {
  chats: [{ source_id: "local", chat_id: "one" }],
  turns: null,
  start: 1000,
  end: 2000,
  projects: ["mash"],
  agents: ["codex"],
  exporters: ["hermes-engineer"],
  sources: ["local"],
  exclude_subagents: true,
};

describe("canonical history selection", () => {
  it("retains all filters and missing-date coverage through query results and saved reports", () => {
    expect(parseHistorySelection(scope)).toEqual(scope);
    const result = {
      ...distributions.histogram,
      provenance: { ...distributions.histogram.provenance, scope, excluded_undated_messages: 3 },
    };
    expect(parseResult(result).provenance).toEqual(result.provenance);
    const report = parseReport({
      id: "report",
      revision: 1,
      created_at: "2026-11-20",
      updated_at: "2026-11-20",
      needs_refresh: false,
      result,
      definition: {
        scope: "local",
        selection: scope,
        name: "Duration",
        collection: "Saved",
        sql: "SELECT 1",
        parameters: {},
        period: null,
        time_zone: "UTC",
        chart: result.visualization,
        show_legend: true,
        refresh: "manual",
      },
    });
    expect(report.definition.selection).toEqual(scope);
    expect(report.result?.provenance).toEqual(result.provenance);
  });
  it("retains source-qualified turns and intentionally empty selections", () => {
    const turns = { turns: [{ source_id: "local", chat_id: "one", turn_id: "turn" }] };
    expect(parseHistorySelection(turns)).toEqual(turns);
    expect(parseHistorySelection({ chats: [] })).toEqual({ chats: [] });
    expect(parseHistorySelection({ exporters: [] })).toEqual({ exporters: [] });
    expect(parseHistorySelection(null)).toBeNull();
  });
  it.each([
    { chats: [], turns: [] },
    { start: 2000, end: 1000 },
    { start: 1.5 },
    { start: "2026-11-20" },
    { turns: [{ source_id: "local", turn_id: "turn" }] },
    { agents: ["unknown-agent"] },
    { exporters: [12] },
    { exclude_subagents: "false" },
    { new_filter: true },
  ])("rejects malformed or unsupported scopes %o", (scope) => {
    expect(() => parseHistorySelection(scope)).toThrow();
  });
  it.each([-1, 0.5, "3", null, Infinity])("rejects invalid undated counts %s", (count) => {
    expect(() =>
      parseResult({
        ...distributions.histogram,
        provenance: { ...distributions.histogram.provenance, excluded_undated_messages: count },
      }),
    ).toThrow("undated-message count");
  });
});
