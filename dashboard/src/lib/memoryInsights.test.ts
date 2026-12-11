import { describe, expect, it } from "vitest";
import {
  logCovering,
  logEmpty,
  logOff,
  logYoung,
  memoryFull,
  memoryNone,
  memoryNow,
  memoryUnread,
} from "../stories/memoryInsightFixtures";
import {
  ageBins,
  askedChart,
  askedRecords,
  logNote,
  missChart,
  missTool,
  savedChart,
  shortStatement,
  weekOf,
} from "./memoryInsights";
import { memoryQueries, memoryQuery } from "./memoryQueries";
import { memoryData } from "./memoryRows";

const DAY = 86_400_000;
const records = memoryFull.records;

describe("the memory tab's queries", () => {
  it("reads the service's memory views, scoped to the chosen machine", () => {
    expect(memoryQueries.records).toContain("FROM memory_records");
    expect(memoryQueries.reads).toContain("FROM memory_reads");
    expect(memoryQueries.confirmations).toContain("FROM memory_events");
    expect(memoryQueries.misses).toContain("FROM memory_misses");
    expect(memoryQuery("reads", { kind: "all" }).nodes).toBeUndefined();
    expect(memoryQuery("reads", { kind: "node", node: "laptop" }).nodes).toEqual(["laptop"]);
  });
});

describe("records saved each week", () => {
  it("puts a record in the week of the home time zone", () => {
    // 23:30 UTC on Sunday is already Monday in Tokyo.
    const sunday = Date.UTC(2026, 10, 29, 23, 30);
    expect(weekOf(sunday, "UTC")).toBe("2026-11-23");
    expect(weekOf(sunday, "Asia/Tokyo")).toBe("2026-11-30");
  });

  it("counts every record once, by project or by kind, and keeps empty weeks", () => {
    const chart = savedChart(records, "project", "UTC");
    expect(chart.total).toBe(20);
    expect(chart.points.reduce((sum, point) => sum + point.value, 0)).toBe(20);
    expect(chart.weeks[0]).toBe("2026-09-07");
    expect(chart.weeks.at(-1)).toBe("2026-12-07");
    // Every week from the first to the last, a week apart.
    expect(chart.weeks).toHaveLength(14);
    expect(chart.seriesOrder).toEqual([
      "atlas",
      "beacon",
      "orchard",
      "northstar",
      "Personal",
      "Other",
    ]);
    expect(chart.earlier).toBe(0);
    const kinds = savedChart(records, "kind", "UTC");
    expect(new Set(kinds.points.map((point) => point.series))).toEqual(
      new Set(["decision", "preference", "note"]),
    );
  });

  it("lists the records behind a week", () => {
    const chart = savedChart(records, "project", "UTC");
    const week = chart.byWeek.get("2026-11-16") ?? [];
    expect(week.map((record) => record.statement)).toEqual([
      "Atlas deploys from main once the checks pass.",
      "Atlas keeps one changelog entry for each release.",
    ]);
  });
});

describe("what agents asked for", () => {
  it("counts asked reads by agent and keeps the plugin's showings apart", () => {
    const chart = askedChart(memoryFull);
    const top = chart.top[0];
    expect(top?.record.statement).toBe(
      "Explain the plan before a change that touches more than three files.",
    );
    expect(top?.asked).toBe(14);
    expect(top?.shown).toBe(41);
    expect(top?.agents).toEqual([
      { agent: "claude-code", asked: 8 },
      { agent: "codex", asked: 4 },
      { agent: "opencode", asked: 2 },
    ]);
    expect(top?.lastAskedAt).toBe(memoryNow - DAY);
    expect(chart.askedTotal).toBe(47);
    expect(chart.shownTotal).toBe(58);
    // One point for each record and agent that asked.
    expect(chart.points.filter((point) => point.label === top?.record.key)).toHaveLength(3);
  });

  it("names the records in use that nobody asked for, not replaced or withdrawn ones", () => {
    const chart = askedChart(memoryFull);
    expect(chart.top).toHaveLength(8);
    expect(chart.more).toBe(1);
    expect(chart.never).toHaveLength(9);
    expect(chart.never.every((item) => item.asked === 0)).toBe(true);
    expect(chart.never.map((item) => item.record.statement)).not.toContain(
      "Atlas deploys from the release branch.",
    );
    expect(askedChart(memoryUnread).top).toEqual([]);
  });

  it("shortens a statement for an axis", () => {
    expect(shortStatement("Use pnpm.")).toBe("Use pnpm.");
    expect(shortStatement("a".repeat(60), 10)).toBe(`${"a".repeat(9)}…`);
  });
});

describe("since an agent last asked", () => {
  const count = (bins: ReturnType<typeof ageBins>) =>
    Object.fromEntries(bins.bins.map((bin) => [bin.id, bin.records.length]));

  it("bins records in use by their last asked read, save or confirmation", () => {
    const bins = ageBins(memoryFull, logCovering, memoryNow);
    expect(bins.covered).toBe(true);
    expect(bins.total).toBe(18);
    expect(count(bins)).toEqual({ recent: 6, earlier: 3, quiet: 0, fresh: 9 });
  });

  it("calls a record quiet only when the log reaches back 90 days", () => {
    // Without the person's confirmation and its reads, the oldest record is
    // 92 days old and unasked.
    const unconfirmed = { ...memoryUnread, confirmed: new Map<string, number>() };
    expect(count(ageBins(unconfirmed, logCovering, memoryNow))).toMatchObject({ quiet: 1 });
    const young = ageBins(unconfirmed, logYoung, memoryNow);
    expect(young.covered).toBe(false);
    expect(count(young)).toEqual({ recent: 0, earlier: 0, untold: 1, fresh: 17 });
    // Confirming it three weeks ago makes it fresh again.
    expect(count(ageBins(memoryUnread, logCovering, memoryNow))).toMatchObject({ quiet: 0 });
    expect(ageBins(memoryNone, logCovering, memoryNow).total).toBe(0);
  });
});

describe("recalls that came back empty", () => {
  it("counts them by project and by who looked", () => {
    const chart = missChart(memoryFull.misses);
    expect(chart.total).toBe(6);
    expect(chart.projects).toEqual(["lantern", "northstar", "Personal"]);
    expect(chart.points).toContainEqual(
      expect.objectContaining({ label: "lantern", series: "Mash's plugin looked", value: 3 }),
    );
    const first = chart.byProject.get("lantern")?.[0];
    expect(first && missTool(first)).toBe("Mash's plugin, at the start of a session");
    const asked = chart.byProject.get("northstar")?.[0];
    expect(asked && missTool(asked)).toBe("Codex asked");
  });

  it("leaves out the dashboard's own searches", () => {
    const result = (names: string[], rows: (string | number | boolean | null)[][]) => ({
      columns: names.map((name) => ({ name, type: "TEXT" })),
      rows,
      truncated: false,
      warnings: [],
      visualization: null,
      provenance: { source_revision: "", sources: [], sql: "", parameters: {}, executed_at: "" },
    });
    const data = memoryData({
      records: result([], []),
      reads: null,
      confirmations: null,
      misses: result(
        ["read_at", "tool", "asked", "scope_kind", "project", "agent", "chat_id", "node_id"],
        [
          [1, "dashboard", true, "personal", null, null, null, "laptop"],
          [2, "file_hint", false, "local_project", "/home/sam/code/atlas/", "codex", "c", "laptop"],
        ],
      ),
    });
    expect(data.misses).toHaveLength(1);
    expect(data.misses[0]?.project).toBe("atlas");
    expect(data.misses[0] && missTool(data.misses[0])).toBe("Mash's plugin, beside a file");
  });
});

describe("what the page says of the usage log", () => {
  it("says since when it counts", () => {
    expect(logNote(logYoung, "UTC")).toEqual({
      state: "counting",
      text: "Counted since Nov 30, 2026, the oldest read the usage log holds.",
    });
    expect(logNote({ recording: false, since: logYoung.since }, "UTC").text).toContain(
      "The log is off now",
    );
  });

  it("tells a log that is off from one that is empty", () => {
    expect(logNote(logOff, "UTC").state).toBe("off");
    expect(logNote(logEmpty, "UTC").state).toBe("empty");
    expect(logNote(null, "UTC").state).toBe("empty");
  });
});

describe("records with their reads", () => {
  it("gives every record counts, zero when nobody read it", () => {
    const all = askedRecords(memoryFull);
    expect(all).toHaveLength(20);
    expect(all.filter((item) => item.asked > 0)).toHaveLength(9);
  });
});
