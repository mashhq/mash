import { parse, View } from "vega";
import { expressionInterpreter } from "vega-interpreter";
import { compile } from "vega-lite";
import { afterEach, describe, expect, it, vi } from "vitest";
import { agents } from "./agents";
import { seriesEntries } from "./chartView";
import type { InsightResult, Scalar } from "./insights";
import { questionChart, usageCharts } from "./usageCharts";
import { themedSpec } from "./vegaChart";

function result(columns: readonly string[], rows: readonly (readonly Scalar[])[]): InsightResult {
  return {
    columns: columns.map((name) => ({ name, type: "fixture" })),
    rows,
    truncated: false,
    warnings: [],
    visualization: null,
    provenance: {
      source_revision: "test",
      sources: [],
      sql: "",
      parameters: {},
      executed_at: "2026-12-01T00:00:00Z",
    },
  };
}

const prompts = result(
  ["day", "agent", "machine", "prompts"],
  [
    ["2026-12-02", "codex", "laptop", 3],
    ["2026-12-01", "codex", "laptop", 5],
    ["2026-12-01", "codex", "desktop", 7],
    ["2026-12-01", "claude-code", "desktop", 2],
  ],
);

afterEach(() => vi.unstubAllGlobals());

/** Known agents first, in their listed order; others after them. */
const order = (agent: string): number => {
  const index = Object.keys(agents).indexOf(agent);
  return index < 0 ? Number.MAX_SAFE_INTEGER : index;
};

describe("linked usage chart data", () => {
  it("aggregates across days and machines while keeping filter identities", () => {
    const charts = usageCharts(prompts);
    expect([charts.prompts, charts.agents, charts.machines]).toEqual([17, 2, 2]);
    expect(charts.daily.points.map((point) => point.value)).toEqual([12, 2, 3]);
    expect(charts.daily.filters[0]).toEqual({
      since: "2026-12-01",
      until: "2026-12-01",
      agent: "codex",
    });
    expect(charts.byAgent.points.map((point) => point.value)).toEqual([15, 2]);
    expect(charts.byAgent.filters[0]).toEqual({ agent: "codex" });
    const laptop = charts.byMachine.points.find((point) => point.label === "laptop");
    expect(laptop?.value).toBe(8);
    expect(charts.byMachine.filters[laptop?.row ?? -1]).toEqual({
      agent: "codex",
      machine: "laptop",
    });
    expect(charts.byMachine.spec).toBeNull();
    expect(charts.byMachine.view).toMatchObject({ valueTitle: "Prompts", integer: true });
  });

  it("preserves missing duration groups without inventing zero timings", () => {
    const chart = questionChart(
      "turns",
      result(
        ["agent", "turns", "timed_turns", "mean_seconds", "p95_seconds"],
        [
          ["codex", 10, 8, 0, 3],
          ["claude-code", 5, 0, null, null],
        ],
      ),
    );
    expect(chart.points.map((point) => point.value)).toEqual([0, 3]);
    expect(chart.unavailable).toEqual(["Claude Code"]);
    expect(chart.note).toContain("8 of 15 turns");
    expect(chart.filters).toEqual([{ agent: "codex" }, { agent: "codex" }]);
  });

  it("keeps known agent colors stable across chart types and filtered results", () => {
    const all = usageCharts(prompts);
    const filtered = usageCharts({
      ...prompts,
      rows: prompts.rows.filter((row) => row[1] === "codex"),
    });
    const models = questionChart(
      "models",
      result(
        ["model", "agent", "messages", "missing_model"],
        [["Example model", "codex", 10, false]],
      ),
    );
    const responses = questionChart(
      "responses",
      result(["agent", "responses", "mean_characters"], [["codex", 10, 50]]),
    );
    const sessions = questionChart(
      "sessions",
      result(["bin_start", "bin_end", "agent", "sessions"], [[0, 5, "codex", 10]]),
    );
    for (const chart of [all.byAgent, filtered.byAgent, responses]) {
      expect(chart.spec).toMatchObject({
        encoding: { color: { scale: { domain: Object.keys(agents) } } },
      });
    }
    // The charts the dashboard draws itself colour agents in the same order.
    const codex = `var(--chart-${Object.keys(agents).indexOf("codex") + 1})`;
    for (const chart of [all.daily, filtered.daily, models, sessions]) {
      expect(chart.spec).toBeNull();
      const entries = seriesEntries(chart.points, chart.view.seriesOrder, chart.view.seriesLabel);
      expect(entries.find((entry) => entry.name === "codex")).toMatchObject({
        color: codex,
        label: "Codex",
      });
    }
    expect(all.byAgent.spec).toMatchObject({ encoding: { color: { legend: null } } });
    expect(responses.spec).toMatchObject({ encoding: { color: { legend: null } } });
  });

  it("shows readable agent axis labels and retains unknown agents and raw filters", () => {
    const charts = usageCharts({
      ...prompts,
      rows: [...prompts.rows, ["2026-12-01", "future-agent", "laptop", 1]],
    });
    expect(charts.byAgent.points.map((point) => point.label)).toEqual([
      "Codex",
      "Claude Code",
      "future-agent",
    ]);
    expect(charts.byMachine.points.map((point) => point.series)).toContain("Claude Code");
    expect(charts.byAgent.filters[1]).toEqual({ agent: "claude-code" });
    expect(charts.byAgent.filters[2]).toEqual({ agent: "future-agent" });
    const daily = charts.daily;
    const names = seriesEntries(daily.points, daily.view.seriesOrder).map((entry) => entry.name);
    expect(names).toEqual(
      ["claude-code", "codex", "future-agent"].toSorted(
        (left, right) => order(left) - order(right),
      ),
    );
    const responses = questionChart(
      "responses",
      result(["agent", "responses", "mean_characters"], [["claude-code", 5, 25]]),
    );
    expect(responses.points[0]?.label).toBe("Claude Code");
    expect(responses.filters[0]).toEqual({ agent: "claude-code" });
  });

  it("retains unknown models and counts them separately from model names", () => {
    const chart = questionChart(
      "models",
      result(
        ["model", "agent", "messages", "missing_model"],
        [
          ["Unknown model", "codex", 3, true],
          ["Unknown model", "codex", 5, false],
        ],
      ),
    );
    expect(chart.points.map((point) => point.value)).toEqual([3, 5]);
    expect(chart.note).toBe("3 messages have no recorded model.");
  });

  it("orders session bins numerically and labels the unbounded final bin", () => {
    const chart = questionChart(
      "sessions",
      result(
        ["bin_start", "bin_end", "agent", "sessions"],
        [
          [240, null, "codex", 2],
          [15, 30, "codex", 4],
          [5, 15, "codex", 8],
        ],
      ),
    );
    expect(chart.points.map((point) => point.label)).toEqual(["5–15", "15–30", "240+"]);
    expect(chart.filters[2]).toEqual({ agent: "codex" });
    expect(chart.view).toMatchObject({ valueTitle: "Sessions", integer: true, horizontal: false });
  });

  it("ranks the top 20 models across agents and preserves all unknown model counts", () => {
    const models = result(
      ["model", "agent", "messages", "missing_model"],
      [
        ...Array.from({ length: 25 }, (_, index): Scalar[] => [
          `Model ${index}`,
          "codex",
          50 - index,
          false,
        ]),
        ["Model 24", "claude-code", 100, false],
        ["Unknown model", "codex", 3, true],
      ],
    );
    const chart = questionChart("models", models);
    expect(new Set(chart.points.map((point) => point.label)).size).toBe(20);
    expect(chart.points[0]?.label).toBe("Model 24");
    expect(chart.points.filter((point) => point.label === "Model 24")).toHaveLength(2);
    expect(chart.points.some((point) => point.label === "Unknown model")).toBe(false);
    expect(chart.note).toBe(
      "Top 20 of 26 models by assistant messages. 3 messages have no recorded model.",
    );
    expect(models.rows).toHaveLength(27);
  });

  it("ranks 20 tool groups by mean while retaining full measured-call coverage", () => {
    const tools = result(
      ["project", "tool_name", "calls", "measured_calls", "mean_ms", "p95_ms"],
      [
        ...Array.from({ length: 25 }, (_, index): Scalar[] => [
          "mash",
          `Tool ${index}`,
          10,
          8,
          index * 10,
          index * 12,
        ]),
        [null, "Unknown timing", 5, 0, null, null],
      ],
    );
    const chart = questionChart("tools", tools);
    expect(new Set(chart.points.map((point) => point.label)).size).toBe(20);
    expect(chart.points).toHaveLength(40);
    expect(chart.points[0]).toMatchObject({ label: "Tool 24 · mash", series: "Mean", value: 240 });
    expect(chart.points.at(-1)?.label).toBe("Tool 5 · mash");
    expect(chart.note).toBe(
      "Top 20 of 25 measured tool and project groups by mean duration. 200 of 255 calls have measured durations.",
    );
    expect(chart.unavailable).toEqual(["Unknown timing · Unknown project"]);
    expect(tools.rows).toHaveLength(26);
  });

  it("leaves missing projects unfiltered and distinguishes measured calls", () => {
    const chart = questionChart(
      "tools",
      result(
        ["project", "tool_name", "calls", "measured_calls", "mean_ms", "p95_ms"],
        [
          [null, "Read", 4, 2, 8, 12],
          ["mash", "Bash", 6, 0, null, null],
        ],
      ),
    );
    expect(chart.note).toBe("2 of 10 calls have measured durations.");
    expect(chart.points[0]?.label).toBe("Read · Unknown project");
    expect(chart.filters).toEqual([{}, {}]);
    expect(chart.unavailable).toEqual(["Bash · mash"]);
  });

  it("names days on the daily chart and counts in whole numbers", () => {
    const daily = usageCharts(prompts).daily;
    expect(daily.kind).toBe("stacked_bar");
    expect(daily.view).toMatchObject({ valueTitle: "Prompts", integer: true });
    expect(daily.view.categoryLabel("2026-12-01")).toBe(
      new Date(Date.UTC(2026, 11, 1)).toLocaleDateString(undefined, {
        month: "short",
        day: "numeric",
        timeZone: "UTC",
      }),
    );
    const models = questionChart(
      "models",
      result(
        ["model", "agent", "messages", "missing_model"],
        [["Example model", "codex", 1, false]],
      ),
    );
    expect(models.view).toMatchObject({ valueTitle: "Messages", horizontal: true, integer: true });
  });

  it("renders small counts with integer ticks and preserves fractional timing axes", async () => {
    vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: () => "#777777" }));
    const byAgent = usageCharts({
      ...prompts,
      rows: [["2026-12-01", "codex", "laptop", 1]],
    }).byAgent;
    if (!byAgent.spec) throw new Error("Expected a Vega-Lite chart");
    const themed = themedSpec(byAgent.spec, {} as HTMLElement, 320, 260, true);
    if (!("mark" in themed)) throw new Error("Expected a Vega-Lite unit chart");
    const view = new View(parse(compile(themed).spec, undefined, { ast: true }), {
      expr: expressionInterpreter,
      renderer: "none",
    });
    try {
      await view.runAsync();
      const svg = await view.toSVG();
      expect(svg).toContain(">1<");
      expect(svg).not.toMatch(/>\d+\.\d+</);
    } finally {
      view.finalize();
    }
    const counts = { tickMinStep: 1, format: ",d" };
    expect(usageCharts(prompts).byAgent.spec).toMatchObject({ encoding: { x: { axis: counts } } });
    const tools = questionChart(
      "tools",
      result(
        ["project", "tool_name", "calls", "measured_calls", "mean_ms", "p95_ms"],
        [["mash", "Read", 1, 1, 0.2, 0.2]],
      ),
    );
    expect(tools.spec).not.toHaveProperty("encoding.x.axis.tickMinStep");
    expect(tools.view.integer).toBe(false);
  });
});
