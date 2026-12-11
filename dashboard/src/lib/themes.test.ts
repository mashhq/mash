import { describe, expect, it, vi } from "vitest";
import { themeCatalogFixture, themeFixture } from "../demo/themes";
import { list, object, parseResult } from "./insights";
import {
  defaultThemeOptions,
  filterSelection,
  scopeLabel,
  themePython,
  withClusterBudget,
} from "./themeScope";
import { parseThemeResult, runThemes, themeCatalog } from "./themes";

const options = { ...defaultThemeOptions(), selection: {} };
const now = Date.parse("2026-12-03T12:00:00Z");

function withTerms(terms: unknown): unknown {
  const result = themeFixture(options, now);
  return { ...result, topics: list(result.topics).map((topic) => ({ ...object(topic), terms })) };
}

describe("Themes boundary", () => {
  it("gives related chats room for every chat's place and keeps a request's own limits", () => {
    expect(withClusterBudget(options)).toBe(options);
    const clusters = { ...defaultThemeOptions("clusters"), selection: {} };
    expect(withClusterBudget(clusters).limits?.max_response_bytes).toBe(16_000_000);
    expect(parseThemeResult(themeFixture(withClusterBudget(clusters), now)).kind).toBe("clusters");
    const own = {
      ...clusters,
      limits: {
        max_units: 500,
        max_text_bytes: 8_000_000,
        timeout_ms: 120_000,
        max_response_bytes: 2_000_000,
      },
    };
    expect(withClusterBudget(own)).toBe(own);
  });

  it("retains measured term weights through the normal analysis API", async () => {
    const terms = [
      { term: "tests", weight: 0.18 },
      { term: "reliability", weight: 0.07 },
    ];
    const fetch = vi
      .spyOn(globalThis, "fetch")
      .mockResolvedValue(new Response(JSON.stringify(withTerms(terms))));
    try {
      const result = await runThemes(options, new AbortController().signal);
      expect(result.summaries[0]?.terms).toEqual(terms);
    } finally {
      fetch.mockRestore();
    }
  });
  it("keeps older topics and cluster summaries without measured terms empty", () => {
    for (const action of ["topics", "clusters"] as const) {
      const fixture = themeFixture({ ...options, action }, now);
      if (action === "topics")
        fixture.topics = list(fixture.topics).map((topic) => {
          const previous = { ...object(topic) };
          delete previous.terms;
          return previous;
        });
      const result = parseThemeResult(fixture);
      expect(result.summaries.every((summary) => summary.terms.length === 0)).toBe(true);
    }
  });
  it.each([0, -0.1, 1.01, Number.NaN, Number.POSITIVE_INFINITY, "0.2", null])(
    "rejects malformed term weight %s",
    (weight) => {
      expect(() => parseThemeResult(withTerms([{ term: "tests", weight }]))).toThrow();
    },
  );
  it("validates term text and the bounded array while retaining full component weights", () => {
    expect(() => parseThemeResult(withTerms([{ term: "", weight: 1 }]))).toThrow();
    expect(() => parseThemeResult(withTerms(null))).toThrow();
    const terms = Array.from({ length: 25 }, (_, index) => ({
      term: `term ${index}`,
      weight: 0.01,
    }));
    expect(parseThemeResult(withTerms(terms)).summaries[0]?.terms).toEqual(terms);
    expect(() =>
      parseThemeResult(withTerms([...terms, { term: "extra", weight: 0.01 }])),
    ).toThrow();
    expect(parseThemeResult(withTerms([{ term: "only", weight: 1 }])).summaries[0]?.terms).toEqual([
      { term: "only", weight: 1 },
    ]);
  });
  it("keeps untitled canonical chats selectable with their exact source identity", async () => {
    const catalog = themeCatalogFixture(now);
    const chat = catalog.chats[0];
    if (!chat) throw new Error("Missing fixture chat");
    const fetch = vi
      .spyOn(globalThis, "fetch")
      .mockResolvedValue(
        new Response(JSON.stringify({ ...catalog, chats: [{ ...chat, title: null }] })),
      );
    try {
      const result = await themeCatalog(new AbortController().signal);
      expect(result.chats).toEqual([
        expect.objectContaining({ source_id: chat.source_id, id: chat.id, title: "Untitled chat" }),
      ]);
    } finally {
      fetch.mockRestore();
    }
  });
  it("keeps source-qualified members aligned with each topic weight", () => {
    const result = parseThemeResult(themeFixture(options, now));
    expect(result.kind).toBe("topics");
    for (const summary of result.summaries) {
      const members = result.all_memberships[summary.id] ?? [];
      expect(members.every((member) => member.ref.source_id && member.ref.chat_id)).toBe(true);
      expect(members.reduce((sum, member) => sum + (member.weight ?? 0), 0)).toBeCloseTo(
        summary.value,
      );
      expect(result.memberships[summary.id]?.every((member) => (member.weight ?? 0) >= 0.2)).toBe(
        true,
      );
    }
    expect(result.charts.timeline?.visualization?.type).toBe("stacked_area");
  });
  it("rejects a truncated or misaligned membership vector", () => {
    const result = themeFixture(options, now);
    expect(() => parseThemeResult({ ...result, topic_weights: { "group-0": [1] } })).toThrow(
      "mismatched theme memberships",
    );
  });
  it("only offers positively weighted units as topic evidence", () => {
    const raw = themeFixture(options, now);
    const original = parseThemeResult(raw);
    const weights = Object.fromEntries(
      original.summaries.map((topic) => [
        topic.id,
        Array.from({ length: original.coverage.analysed_units }, (_, index) =>
          index === 0 ? 1 : 0,
        ),
      ]),
    );
    const result = parseThemeResult({ ...raw, topic_weights: weights });
    for (const members of Object.values(result.memberships)) {
      expect(members).toHaveLength(1);
      expect(members[0]?.weight).toBe(1);
    }
  });
  it("distinguishes one selected whole chat from its individual turns", () => {
    const selection = { chats: [{ source_id: "a", chat_id: "one" }] };
    expect(scopeLabel({ ...options, selection }, "UTC")).toBe("1 selected chat");
    expect(scopeLabel({ ...options, selection, unit: "turn" }, "UTC")).toBe("One chat, by turn");
  });
  it("labels each combination of UTC date bounds truthfully", () => {
    const start = "2026-11-01T00:00:00Z";
    const end = "2026-12-01T00:00:00Z";
    const format = new Intl.DateTimeFormat(undefined, {
      month: "short",
      day: "numeric",
      timeZone: "UTC",
    });
    const first = format.format(new Date(start));
    const last = format.format(new Date("2026-11-30T00:00:00Z"));
    expect(
      scopeLabel({ ...options, selection: { start, end: null, projects: ["mash"] } }, "UTC"),
    ).toBe(`Since ${first} · mash`);
    expect(scopeLabel({ ...options, selection: { start: null, end } }, "UTC")).toBe(
      `Through ${last} · All projects`,
    );
    expect(scopeLabel({ ...options, selection: { start, end } }, "UTC")).toBe(
      `${first}–${last} · All projects`,
    );
    expect(scopeLabel({ ...options, selection: { start: null, end: null } }, "UTC")).toBe(
      "All time · All projects",
    );
  });
  it("preserves selected turns when running another analysis", () => {
    const first = parseThemeResult(themeFixture({ ...options, unit: "turn" }, now));
    const ref = Object.values(first.memberships)[0]?.[0]?.ref;
    expect(ref?.turn_id).toBeTruthy();
    if (!ref) throw new Error("Missing fixture turn");
    const next = parseThemeResult(
      themeFixture(
        { ...options, unit: "turn", action: "clusters", selection: { turns: [ref] } },
        now,
      ),
    );
    expect(
      Object.values(next.memberships)
        .flat()
        .map((member) => member.ref),
    ).toEqual([ref]);
  });
  it("includes inclusive UI dates as an exclusive end", () => {
    expect(
      filterSelection(
        {
          since: "2026-11-01",
          until: "2026-11-30",
          project: "p",
          agent: "claude-code",
          machine: "",
        },
        "node-a",
        "UTC",
      ),
    ).toEqual({
      start: "2026-11-01T00:00:00.000Z",
      end: "2026-12-01T00:00:00.000Z",
      projects: ["p"],
      agents: ["claude-code"],
      sources: ["node-a"],
    });
  });
  it("counts the scope's days in the home time zone, across a daylight-saving change", () => {
    const dates = { since: "2026-10-31", until: "2026-11-01", project: "", agent: "", machine: "" };
    // 1 November 2026 has 25 hours in New York; the scope ends at its own midnight.
    const selection = filterSelection(dates, "", "America/New_York");
    expect(selection).toMatchObject({
      start: "2026-10-31T04:00:00.000Z",
      end: "2026-11-02T05:00:00.000Z",
    });
    const day = (value: string) =>
      new Intl.DateTimeFormat(undefined, {
        month: "short",
        day: "numeric",
        timeZone: "UTC",
      }).format(new Date(value));
    // Read back in the same zone the label names the days chosen, not UTC's.
    expect(scopeLabel({ ...options, selection }, "America/New_York")).toBe(
      `${day("2026-10-31")}–${day("2026-11-01")} · All projects`,
    );
    expect(scopeLabel({ ...options, selection }, "UTC")).toBe(
      `${day("2026-10-31")}–${day("2026-11-02")} · All projects`,
    );
    expect(filterSelection(dates, "", "Asia/Kolkata")).toMatchObject({
      start: "2026-10-30T18:30:00.000Z",
      end: "2026-11-01T18:30:00.000Z",
    });
    expect(filterSelection({ ...dates, since: "2026-02-30", until: "" }, "", "UTC")).toMatchObject({
      start: null,
      end: null,
    });
  });
  it("starts on the last thirty days in the home time zone, today included", () => {
    vi.useFakeTimers();
    try {
      // 02:00 UTC on 2 November is still 1 November in New York.
      vi.setSystemTime(Date.parse("2026-11-02T02:00:00Z"));
      expect(defaultThemeOptions("topics", "America/New_York").selection).toEqual({
        start: "2026-10-03T04:00:00.000Z",
        end: "2026-11-02T05:00:00.000Z",
      });
      expect(defaultThemeOptions().selection).toEqual({
        start: "2026-10-04T00:00:00.000Z",
        end: "2026-11-03T00:00:00.000Z",
      });
    } finally {
      vi.useRealTimers();
    }
  });
  it("makes the SDK example carry selected refs, recipe and requested counts", () => {
    const result = parseThemeResult(
      themeFixture(
        {
          ...options,
          action: "clusters",
          group_count: 3,
          seed: 42,
          embeddings: { recipe: "configured", device: "cpu" },
        },
        now,
      ),
    );
    const code = themePython(result);
    expect(code).toContain("insights.connect()");
    expect(code).toContain("group_count=3");
    expect(code).toContain("seed=42");
    expect(code).toContain('LocalEmbeddings(device="cpu")');
    expect(code).toContain(
      '.map(layout="groups").chart(kind="scatter", x="x", y="y", color="cluster_id")',
    );
    expect(themePython(result, undefined, "map")).toContain(
      '.map().chart(kind="scatter", x="x", y="y", color="cluster_id")',
    );
  });
});

describe("chart definitions beside the hint", () => {
  it("are ignored: the dashboard draws from the rows and the hint", () => {
    const raw = themeFixture(options, now);
    const charts = object(raw.charts);
    const timeline = object(charts.timeline);
    const vega = { $schema: "https://vega.github.io/schema/vega/v5.json", data: [{ url: "x" }] };
    const parsed = parseThemeResult({
      ...raw,
      charts: { ...charts, timeline: { ...timeline, vega_lite: vega, vega } },
    });
    expect(parsed.charts.timeline).not.toHaveProperty("vega");
    expect(parsed.charts.timeline).not.toHaveProperty("vega_lite");
  });
  it("leaves existing SQL responses without a spec readable", () => {
    const result = {
      columns: [],
      rows: [],
      warnings: [],
      visualization: null,
      truncated: false,
      provenance: {
        sql: "select 1",
        parameters: {},
        source_revision: "s",
        sources: [],
        executed_at: "2026-12-03T12:00:00Z",
      },
    };
    expect(parseResult(result)).toEqual(result);
  });
});
