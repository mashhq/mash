import { describe, expect, it } from "vitest";
import { themeFixture } from "../demo/themes";
import { list, object } from "./insights";
import {
  defaultThemeControls,
  defaultThemePresentation,
  parseThemeControls,
  parseThemePresentation,
} from "./themeControls";
import { presentThemes, sameThemeSources } from "./themePresentation";
import { defaultThemeOptions, themePython } from "./themeScope";
import { parseThemeOptions, parseThemeResult } from "./themes";

const options = { ...defaultThemeOptions(), selection: {} };
const now = Date.parse("2026-12-03T12:00:00Z");
const qualification = {
  status: "excluded",
  chats: 1,
  days: 1,
  projects: 1,
  units: 1,
  threshold: 0.3,
  reasons: ["min_chats"],
};

describe("Themes controls", () => {
  it("starts a UMAP display while keeping semantic clustering explicit and preserving legacy defaults", () => {
    expect(defaultThemeOptions("clusters").controls).toMatchObject({
      cluster_algorithm: "auto",
      projection: "umap",
    });
    expect(parseThemeControls({})).toMatchObject({ cluster_algorithm: "auto", projection: "pca" });
    const next = defaultThemeOptions("clusters");
    expect(parseThemeOptions(next).controls).toEqual(next.controls);
    const semantic = {
      ...next,
      controls: {
        ...defaultThemeControls(),
        cluster_algorithm: "semantic" as const,
        projection: "umap" as const,
      },
    };
    expect(() => parseThemeOptions({ ...semantic, group_count: 5 })).toThrow(
      "automatic group count",
    );
    const result = parseThemeResult(themeFixture({ ...semantic, selection: {} }, now));
    expect(themePython(result, false)).toContain('cluster_algorithm="semantic"');
    expect(themePython(result, false)).toContain('projection="umap"');
  });
  it("loads old requests and presentation with compatible defaults", () => {
    expect(parseThemeControls(undefined)).toEqual(defaultThemeControls());
    expect(parseThemePresentation(undefined)).toEqual(defaultThemePresentation());
    const legacy = { ...options };
    delete legacy.controls;
    expect(parseThemeOptions(legacy).controls).toBeUndefined();
  });
  it("round trips every control and preserves stable category identity", () => {
    const controls = {
      ...defaultThemeControls(),
      topic_algorithm: "lda" as const,
      cluster_algorithm: "hdbscan" as const,
      min_cluster_size: 3,
      min_samples: 2,
      projection: "tsne" as const,
      exclude_subagents: true,
      exclude_repeated_paragraphs: true,
      exclude_runtime_notices: true,
      exclude_terms: ["run this"],
      exclude_paths: true,
      label_exclude_terms: ["work"],
      label_exclude_paths: true,
      focus: { description: "Product decisions", min_similarity: 0.4 },
      categories: [
        {
          id: "design",
          name: "Product design",
          description: "Interface design decisions",
          examples: ["Improving navigation"],
        },
      ],
      category_threshold: 0.4,
      qualification: { min_chats: 3, min_days: 2, min_projects: 1, min_weight: 0.2 },
    };
    expect(parseThemeOptions({ ...options, controls }).controls).toEqual(controls);
    expect(
      themePython(parseThemeResult(themeFixture({ ...options, controls }, now)), false),
    ).toContain("exclude_runtime_notices=True");
  });
  it.each([
    { topic_algorithm: "unknown" },
    { cluster_algorithm: "dbscan" },
    { projection: "unknown" },
    { category_threshold: Number.NaN },
    { category_threshold: 1.1 },
    { qualification: { min_weight: -1 } },
    { qualification: { min_chats: 0 } },
    { min_samples: 0 },
    { exclude_subagents: "true" },
    { exclude_runtime_notices: "true" },
    { exclude_runtime_notices: null },
    { exclude_terms: Array(101).fill("word") },
    { exclude_terms: [" "] },
    { focus: { description: "", min_similarity: 0.3 } },
    {
      categories: [
        { id: "x", name: "A", description: "B" },
        { id: "x", name: "C", description: "D" },
      ],
    },
  ])("rejects malformed control %j", (controls) => {
    expect(() => parseThemeControls(controls)).toThrow();
  });
  it("counts Unicode characters when validating text bounds", () => {
    expect(parseThemeControls({ exclude_terms: ["🌱".repeat(200)] }).exclude_terms).toHaveLength(1);
    expect(() => parseThemeControls({ exclude_terms: ["🌱".repeat(201)] })).toThrow();
  });
  it.each(["\u0000", "\u007f", "\u0080", "\u0085", "\u009f"])(
    "rejects category IDs containing Unicode control character %j",
    (control) => {
      expect(() =>
        parseThemeControls({ categories: [{ id: `a${control}b`, name: "A", description: "B" }] }),
      ).toThrow("category ID");
    },
  );
  it("rejects duplicate presentation signatures", () => {
    expect(() =>
      parseThemePresentation({
        labels: [
          { signature: "a", label: "First" },
          { signature: "a", label: "Second" },
        ],
      }),
    ).toThrow();
  });
});

describe("Themes evidence and presentation", () => {
  it("preserves excluded topics and weak scores without renormalizing memberships", () => {
    const fixture = themeFixture(options, now);
    const topics = list(fixture.topics).map((topic) => ({ ...object(topic), qualification }));
    const result = parseThemeResult({ ...fixture, topics });
    const presented = presentThemes(result, defaultThemePresentation());
    expect(presented.summaries).toEqual([]);
    expect(presented.charts.summary?.rows).toEqual([]);
    expect(presented.all_memberships).toBe(result.all_memberships);
    const shown = presentThemes(result, { ...defaultThemePresentation(), show_excluded: true });
    expect(shown.summaries).toHaveLength(topics.length);
    expect(shown.charts.summary?.rows.map((row) => row[2])).toEqual(
      result.summaries.map((topic) => topic.value),
    );
    for (const summary of result.summaries) {
      expect(result.memberships[summary.id]?.every((member) => (member.weight ?? 0) >= 0.3)).toBe(
        true,
      );
      expect(result.all_memberships[summary.id]?.length).toBeGreaterThan(
        result.memberships[summary.id]?.length ?? 0,
      );
    }
  });
  it("uses matched counts and cosine scores for supplied categories", () => {
    const controls = {
      ...defaultThemeControls(),
      categories: [
        { id: "search", name: "Search", description: "Improving retrieval", examples: [] },
      ],
    };
    const result = parseThemeResult(themeFixture({ ...options, controls }, now));
    expect(result.score_kind).toBe("cosine_similarity");
    expect(result.summaries[0]?.value).toBe(result.coverage.analysed_units);
    const python = themePython(result, false, defaultThemePresentation());
    expect(python).toContain("insights.AnalysisControls(");
    expect(python).toContain('categories=[{"id": "search"');
    expect(python).toContain('y="matched_units"');
    expect(python).toContain('kind="line"');
    expect(python).toContain("presentation=display");
  });
  it("renames only exact signature matches even when measured names duplicate", () => {
    const fixture = themeFixture({ ...options, topic_count: 2 }, now);
    const topics = list(fixture.topics).map((topic, index) => ({
      ...object(topic),
      label: "Same",
      signature: `sig-${index}`,
    }));
    const result = parseThemeResult({ ...fixture, topics });
    const view = presentThemes(result, {
      ...defaultThemePresentation(),
      labels: [
        { signature: "sig-1", label: "Renamed" },
        { signature: "stale", label: "Wrong" },
      ],
    });
    expect(view.summaries.map((summary) => summary.label)).toEqual(["Same", "Renamed"]);
    expect(view.charts.summary?.provenance?.presentation.labels).toEqual([
      { signature: "sig-1", label: "Renamed" },
      { signature: "stale", label: "Wrong" },
    ]);
    expect(view.charts.summary?.rows.map((row) => row[1])).toEqual(["Same", "Renamed"]);
    expect(view.summaries.map((summary) => summary.terms)).toEqual(
      result.summaries.map((summary) => summary.terms),
    );
    expect(result.summaries.map((summary) => summary.label)).toEqual(["Same", "Same"]);
  });
  it("hides ungrouped points without mutating measured membership", () => {
    const fixture = themeFixture({ ...options, action: "clusters" }, now);
    const members = list(fixture.membership);
    const charts = object(fixture.charts);
    const map = object(charts.map);
    const rows = list(map.rows).map((row, index) =>
      index ? row : list(row).map((value, column) => (column === 2 ? null : value)),
    );
    const result = parseThemeResult({
      ...fixture,
      ungrouped_count: 1,
      membership: members.map((member, index) =>
        index ? member : { ...object(member), cluster_id: null },
      ),
      charts: { ...charts, map: { ...map, rows } },
    });
    const view = presentThemes(result, { ...defaultThemePresentation(), show_ungrouped: false });
    expect(view.charts.map?.rows.length).toBe(rows.length - 1);
    expect(view.charts.groups?.rows).toEqual(view.charts.map?.rows);
    const mapValues = object(view.charts.map?.vega_lite?.data).values;
    const groupValues = object(view.charts.groups?.vega_lite?.data).values;
    expect(groupValues).toEqual(mapValues);
    expect(list(groupValues).map((row) => object(row).__mash_row)).toEqual(
      rows.slice(1).map((_, index) => index + 1),
    );
    expect(view.memberships.ungrouped).toHaveLength(1);
    expect(result.ungrouped_count).toBe(1);
  });
  it("renames facet headers without changing map coordinates, IDs or color order", () => {
    const result = parseThemeResult(themeFixture({ ...options, action: "clusters" }, now));
    const first = result.summaries[0];
    if (!first?.signature) throw new Error("Missing group signature");
    const renamed = presentThemes(result, {
      ...defaultThemePresentation(),
      labels: [{ signature: first.signature, label: "Renamed group" }],
    });
    const groups = renamed.charts.groups?.vega_lite;
    expect(groups?.resolve).toEqual({ scale: { x: "shared", y: "shared" } });
    expect(object(object(groups?.facet).header).labelExpr).toContain("Renamed group");
    expect(object(object(groups?.spec).encoding).color).toMatchObject({
      scale: { domain: [...result.summaries.map((group) => group.id), "ungrouped"] },
    });
    expect(
      renamed.charts.groups?.rows.map((row) => [row[0], row[1], row[2], row[4], row[5]]),
    ).toEqual(result.charts.map?.rows.map((row) => [row[0], row[1], row[2], row[4], row[5]]));
  });
  it("overrides independently zoomed saved cluster panels while preserving other resolution choices", () => {
    const result = parseThemeResult(themeFixture({ ...options, action: "clusters" }, now));
    const groups = presentThemes(result, defaultThemePresentation()).charts.groups;
    if (!groups?.vega_lite) throw new Error("Missing group chart");
    const resolve = {
      scale: { x: "independent", y: "independent", color: "independent" },
      axis: { x: "independent" },
    };
    const saved = {
      ...result,
      charts: {
        ...result.charts,
        groups: { ...groups, vega_lite: { ...groups.vega_lite, resolve } },
      },
    };
    const presented = presentThemes(saved, defaultThemePresentation());
    expect(presented.charts.groups?.vega_lite?.resolve).toEqual({
      scale: { x: "shared", y: "shared", color: "independent" },
      axis: { x: "independent" },
    });
    expect(saved.charts.groups.vega_lite.resolve).toEqual(resolve);
    expect(presented.charts.groups?.rows).toEqual(saved.charts.groups.rows);
  });
  it("compares only identical full source revision sets", () => {
    const sources = parseThemeResult(themeFixture(options, now)).provenance.sources;
    expect(sameThemeSources(sources, [...sources].reverse())).toBe(true);
    expect(
      sameThemeSources(
        sources,
        sources.map((source) => ({ ...source, record_revision: "changed" })),
      ),
    ).toBe(false);
    expect(
      sameThemeSources(
        sources,
        sources.map((source) => ({ ...source, revision: source.revision + 1 })),
      ),
    ).toBe(false);
    expect(
      sameThemeSources(
        sources,
        sources.map((source) => ({ ...source, record_revision: null })),
      ),
    ).toBe(false);
  });
});
