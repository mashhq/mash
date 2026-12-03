import { afterEach, describe, expect, it, vi } from "vitest";
import { themeCloudFixture, themeTerms } from "../demo/themeClouds";
import { parseChart, parseResult } from "./insights";
import { parseVegaChart, pointSpec, themedSpec } from "./vegaChart";

const cloud = themeCloudFixture({ id: "topic-1", label: "Tests", terms: themeTerms(0) });
const spec = parseVegaChart(cloud.vega);
const host = {} as HTMLElement;

afterEach(() => vi.unstubAllGlobals());

describe("native Vega word clouds", () => {
  it("preserves measured rows and their click identities through the API boundary", () => {
    expect(parseChart(cloud.visualization)?.type).toBe("wordcloud");
    const result = parseResult({
      ...cloud,
      truncated: false,
      provenance: {
        sql: "select term, weight from terms",
        parameters: {},
        snapshot_id: "fixture",
        sources: [],
        executed_at: "2026-12-03T12:00:00Z",
      },
    });
    expect(result.vega).toBe(cloud.vega);
    expect(result.rows).toEqual(cloud.rows);
    expect(result.vega_lite).toBeNull();
    expect(pointSpec([], "wordcloud")).toBeNull();
  });

  it("uses theme tokens and responsive dimensions without replacing measured data", () => {
    if (!spec) throw new Error("Missing fixture chart");
    vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: (name: string) => name }));
    const chart = themedSpec(spec, host, 320, 240, false, 2);
    expect(chart.data).toBe(spec.data);
    expect(chart).toHaveProperty("marks", spec.marks);
    expect(chart).toHaveProperty("width", 320);
    expect(chart).toHaveProperty("height", 240);
    expect(chart).toHaveProperty(
      "signals",
      expect.arrayContaining([
        { name: "cloudColor", value: "--chart-3" },
        { name: "cloudFont", value: "--type-sans" },
      ]),
    );
    expect(chart.title).toBeUndefined();
    expect(chart.background).toBe("transparent");
  });

  it("rejects native chart resource loading and navigation", () => {
    expect(() => parseVegaChart({ ...spec, data: [{ url: "https://example.com" }] })).toThrow(
      "external",
    );
    expect(() => parseVegaChart({ ...spec, marks: [{ type: "image" }] })).not.toThrow();
    expect(() =>
      themedSpec({ ...spec, marks: [{ type: "image" }] }, host, 320, 240, false),
    ).toThrow("text mark");
    expect(() =>
      parseVegaChart({ ...spec, marks: [{ encode: { href: "https://example.com" } }] }),
    ).toThrow("external");
  });

  it("rejects unbounded clouds before rendering", () => {
    expect(() =>
      themedSpec(
        {
          ...spec,
          data: [
            {
              values: Array.from({ length: 26 }, () => ({ term: "test", weight: 1 })),
              transform: [{ type: "wordcloud" }],
            },
          ],
        },
        host,
        320,
        240,
        false,
      ),
    ).toThrow("bounded");
  });
});
