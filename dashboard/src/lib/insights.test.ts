import { describe, expect, it, vi } from "vitest";
import { insightFixture, insightReads } from "../demo/insights";
import distributions from "../stories/insightDistributions.json";
import { MashError } from "./api";
import { chartDomain, chartPoints, chartValues, csv } from "./insightChart";
import { parseInterpretation } from "./insightInterpret";
import {
  activityQuery,
  builtInQuery,
  evidenceQuery,
  repeatedEvidenceQuery,
} from "./insightQueries";
import { parseReport } from "./insightReports";
import { insightRequest, parseChart, parseParameters, parseResult, queryMistake } from "./insights";
import { parseRoute } from "./route.svelte";
import { send } from "./transport";

vi.mock("./transport", () => ({ send: vi.fn() }));

const filters = {
  since: "2026-10-01",
  until: "2026-11-30",
  project: "demo' OR TRUE",
  agent: "codex",
  machine: "laptop",
};
const query = activityQuery(filters, "UTC");
const result = insightFixture(query.sql, query.parameters, Date.UTC(2026, 10, 20));

describe("Insights analytical boundary", () => {
  it("appends machine identity to the demo chat and message discovery columns", () => {
    const schema = insightReads["/api/insights/schema"]();
    for (const name of ["chats", "messages"]) {
      const table = schema.tables.find((table) => table.name === name);
      expect(table?.columns.at(-1)).toMatchObject({ name: "node", type: "TEXT" });
      expect(table?.columns[0]?.name).toBe("source_id");
    }
    expect(schema.tables.find((table) => table.name === "messages")?.columns.slice(-3)).toEqual([
      { name: "dialogue_characters", type: "BIGINT", description: "" },
      { name: "has_dialogue", type: "BOOLEAN", description: "" },
      { name: "node", type: "TEXT", description: "" },
    ]);
  });
  it("preserves distribution chart definitions through the response boundary", () => {
    for (const result of Object.values(distributions)) {
      expect(parseResult(result).visualization).toMatchObject(
        Object.fromEntries(
          Object.entries(result.visualization).filter(([, value]) => value !== null),
        ),
      );
    }
  });
  it.each([
    { type: "histogram", x: "x", bins: [0, 0] },
    { type: "histogram", x: "x", bins: [5, 0] },
    { type: "histogram", x: "x", bins: [0, Infinity] },
    { type: "histogram", x: "x", bins: [0, 1], y: "y" },
    { type: "histogram", x: "x", bins: [0, 1], tooltip: [] },
    { type: "pie", x: "x" },
    { type: "pie", x: "x", y: "y", bins: [0, 1] },
    { type: "bar", x: "x", y: "y", orientation: "sideways" },
  ])("rejects malformed distribution options %o", (definition) => {
    expect(() => parseChart(definition)).toThrow();
  });
  it.each([
    { status: 405, body: null },
    { status: 502, body: "<html>Gateway unavailable</html>" },
    { status: 500, body: '{"unexpected":"response"}' },
  ])("describes HTTP $status failures even without an error record", async ({ status, body }) => {
    vi.mocked(send).mockResolvedValueOnce(new Response(body, { status }));
    await expect(insightRequest("query", new AbortController().signal, {})).rejects.toThrow(
      `Insights request failed (${status}).`,
    );
  });
  it("preserves a structured analytical failure", async () => {
    vi.mocked(send).mockResolvedValueOnce(
      Response.json({ error: { message: "Query exceeded its time limit." } }, { status: 400 }),
    );
    await expect(insightRequest("query", new AbortController().signal, {})).rejects.toThrow(
      "Query exceeded its time limit.",
    );
  });
  it("tells a mistake in the query from a failure to retry", async () => {
    for (const [status, kind, retryable, mistaken] of [
      [400, "usage", false, true],
      [400, "query-timeout", false, true],
      [503, "shared-index", true, false],
    ] as const) {
      vi.mocked(send).mockResolvedValueOnce(
        Response.json({ error: { kind, message: "Explained.", retryable } }, { status }),
      );
      const error = await insightRequest("query", new AbortController().signal, {}).catch(
        (failure: unknown) => failure,
      );
      expect(error).toBeInstanceOf(MashError);
      expect(queryMistake(error)).toBe(mistaken ? "Explained." : undefined);
    }
    expect(queryMistake(new Error("Explained."))).toBeUndefined();
  });
  it("keeps filters in bound parameters and joins by source", () => {
    expect(query.sql).not.toContain(filters.project);
    expect(query.parameters).toEqual({
      from: "2026-10-01T00:00:00.000Z",
      to: "2026-12-01T00:00:00.000Z",
      time_zone: "UTC",
      project: filters.project,
      agent: "codex",
      machine: "laptop",
    });
    expect(activityQuery(filters, "UTC", "agent", "messages").sql).toContain(
      "m.source_id = c.source_id AND m.chat_id = c.id",
    );
    expect(evidenceQuery(filters, "UTC").sql).toContain("c.node AS node_id");
  });
  it("selects and labels a named exporter without mixing other custom agents", () => {
    const query = activityQuery({ ...filters, agent: "custom:reference" }, "UTC", "agent");
    expect(query.parameters.exporter).toBe("reference");
    expect(query.parameters).not.toHaveProperty("agent");
    expect(query.sql).toContain("split_part(c.id, ':', 2) = $exporter");
    expect(query.sql).toContain("concat('custom:', split_part(c.id, ':', 2))");
  });
  it("counts From, Through and weeks in the home time zone", () => {
    // From begins at midnight daylight time, Through ends at midnight standard time.
    const local = activityQuery({ ...filters, since: "2026-11-01" }, "America/New_York");
    expect(local.parameters).toMatchObject({
      from: "2026-11-01T04:00:00.000Z",
      to: "2026-12-01T05:00:00.000Z",
      time_zone: "America/New_York",
    });
    expect(local.sql).toContain(
      "date_trunc('week', timezone(CAST($time_zone AS TEXT), c.started_at))",
    );
    // India is five and a half hours ahead of UTC.
    expect(evidenceQuery(filters, "Asia/Kolkata").parameters).toMatchObject({
      from: "2026-09-30T18:30:00.000Z",
      to: "2026-11-30T18:30:00.000Z",
    });
    expect(evidenceQuery(filters, "Asia/Kolkata").parameters).not.toHaveProperty("time_zone");
    const open = evidenceQuery({ ...filters, since: "", until: "" }, "UTC").parameters;
    expect([open.from, open.to]).toEqual(["0001-01-01T00:00:00Z", "9999-12-31T00:00:00Z"]);
  });
  it("uses chat machine identity in activity and evidence queries", () => {
    const activity = activityQuery(filters, "UTC", "machine", "messages");
    expect(activity.sql).toContain("SELECT c.node AS machine");
    expect(activity.sql).toContain("count(*) AS messages");
    expect(activity.sql).not.toContain("has_dialogue");
    for (const query of [activity, evidenceQuery(filters, "UTC")]) {
      expect(query.sql).toContain("c.node = $machine");
      expect(query.sql).not.toContain("JOIN sources");
    }
  });
  it("retains source machine identity for memories with optional chat evidence", () => {
    const query = builtInQuery("open-questions", filters, "UTC");
    expect(query?.sql).toContain("s.node AS node_id");
    expect(query?.sql).toContain("s.node = $machine");
    expect(query?.sql).toContain("JOIN sources s ON s.id = m.source_id");
    expect(query?.sql).toContain("LEFT JOIN chats c");
    expect(query?.sql).not.toContain("c.node");
  });
  it("accepts canonical result records and rejects malformed rows", () => {
    expect(parseResult(result)).toEqual(result);
    expect(() => parseResult({ ...result, rows: [["missing columns"]] })).toThrow(
      "mismatched columns",
    );
    expect(() =>
      parseResult({ ...result, rows: [result.columns.map(() => ({ nested: true }))] }),
    ).toThrow();
    expect(() => parseResult({ ...result, truncated: "false" })).toThrow();
  });
  it("rejects unsafe parameter shapes and nonfinite numbers", () => {
    expect(() => parseParameters([])).toThrow();
    expect(() => parseParameters({ count: Infinity })).toThrow();
    expect(parseParameters({ text: "hello", count: 2, empty: null })).toEqual({
      text: "hello",
      count: 2,
      empty: null,
    });
  });
  it("keeps model-derived reports distinct from exact matching", () => {
    expect(builtInQuery("repeated-instructions", filters, "UTC")?.sql).toContain(
      "GROUP BY coalesce(m.dialogue_text, m.content)",
    );
    expect(builtInQuery("open-questions", filters, "UTC")?.sql).toContain(
      "m.kind = 'open_question'",
    );
    expect(builtInQuery("experiments", filters, "UTC")).toBeNull();
  });
  it("repeated instructions use dialogue projection and retain legacy content fallback", () => {
    const query = builtInQuery("repeated-instructions", filters, "UTC");
    expect(query?.sql).toContain("coalesce(m.dialogue_text, m.content) AS instruction");
    expect(query?.sql).toContain(
      "length(trim(coalesce(m.dialogue_text, m.content))) BETWEEN 10 AND 2000",
    );
    expect(query?.sql).toContain("c.node = $machine");
    expect(query?.sql).not.toContain("JOIN sources");
    expect(query?.sql).not.toContain("has_dialogue");
    const evidence = repeatedEvidenceQuery(filters, "UTC", "Use focused tests");
    expect(evidence.sql).toContain("nullif(coalesce(m.dialogue_text, m.content), '') IS NOT NULL");
    expect(evidence.sql).toContain("coalesce(m.dialogue_text, m.content) = $instruction");
    expect(evidence.sql).toContain("c.node AS node_id");
    expect(evidence.sql).toContain("c.node = $machine");
    expect(evidence.sql).not.toContain("JOIN sources");
    expect(evidence.sql).not.toContain("has_dialogue");
    expect(evidence.parameters.instruction).toBe("Use focused tests");
  });
  it("recognizes Insights navigation and deep links", () => {
    expect(parseRoute("#/insights")).toEqual({ page: "insights", params: "" });
    expect(parseRoute("#/insights?tab=explore")).toEqual({
      page: "insights",
      params: "tab=explore",
    });
  });
  it("validates saved report revisions", () => {
    expect(() => parseReport({ id: "a", revision: 0, definition: {} })).toThrow();
  });
  it("preserves unknown model measurements and validates evidence fields", () => {
    const model = {
      kind: "experiments",
      model: "fixture",
      source_revision: "1",
      sources: [{ id: "local", node: "laptop" }],
      analyzed_messages: 1,
      matched_messages: 1,
      truncated: false,
      sql: null,
      groups: [
        {
          title: "Run",
          summary: "Measurement absent",
          evidence: [{ source_id: "local", chat_id: "c", message_id: "m", quote: "unknown" }],
          measurements: [{ name: "latency", value: null, unit: "ms" }],
        },
      ],
    };
    expect(parseInterpretation(model).groups[0]?.measurements[0]?.value).toBeNull();
    expect(() => parseInterpretation({ ...model, analyzed_messages: -1 })).toThrow();
  });
});

describe("chart data", () => {
  it("shows scalar chart values as text and ignores unsafe objects", () => {
    expect(
      chartValues({
        Count: 3,
        Missing: null,
        Label: "<script>",
        nested: { bad: true },
        infinite: Infinity,
      }),
    ).toEqual([
      { label: "Count", value: "3" },
      { label: "Missing", value: "Unknown" },
      { label: "Label", value: "<script>" },
    ]);
  });
  it("preserves source row identity and excludes unknown measurements", () => {
    const points = chartPoints(
      ["label", "value"],
      [
        ["a", null],
        ["b", 3],
        ["c", Infinity],
      ],
      { kind: "bar", x: "label", y: "value", series: "" },
    );
    expect(points).toEqual([{ label: "b", series: "value", value: 3, row: 1 }]);
    expect(chartDomain(points)).toEqual({ min: 0, max: 3 });
  });
  it("keeps zero in a signed domain", () => {
    expect(chartDomain([{ label: "a", value: -5, series: "value", row: 0 }])).toEqual({
      min: -5,
      max: 0,
    });
  });
  it("quotes CSV cells without losing punctuation", () => {
    expect(csv(["text"], [['a,"b"\n']])).toBe('"text"\r\n"a,""b""\n"');
  });
});
