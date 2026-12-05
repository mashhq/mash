import { parse, View } from "vega";
import { expressionInterpreter } from "vega-interpreter";
import { compile } from "vega-lite";
import { afterEach, describe, expect, it, vi } from "vitest";
import { themeCloudFixture, themeTerms } from "../demo/themeClouds";
import distributions from "../stories/insightDistributions.json";
import { parseChart, parseResult } from "./insights";
import { parseVegaChart, pointSpec, themedSpec } from "./vegaChart";

const cloud = themeCloudFixture({ id: "topic-1", label: "Tests", terms: themeTerms(0) });
const spec = parseVegaChart(cloud.vega);
const host = {} as HTMLElement;

afterEach(() => vi.unstubAllGlobals());

describe("Vega-Lite runtime compatibility", () => {
  it.each(Object.keys(distributions))(
    "renders Python %s grammar with inline values",
    async (kind) => {
      vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: () => "#777777" }));
      const value = Object.entries(distributions).find(([name]) => name === kind)?.[1];
      if (!value) throw new Error("Missing fixture");
      const result = parseResult(value);
      if (!result.vega_lite) throw new Error("Missing chart");
      const themed = themedSpec(result.vega_lite, host, 320, 280, true);
      if (!("mark" in themed)) throw new Error("Expected a Vega-Lite unit chart");
      const view = new View(parse(compile(themed).spec, undefined, { ast: true }), {
        expr: expressionInterpreter,
        renderer: "none",
      });
      try {
        await view.runAsync();
        const svg = await view.toSVG();
        expect(svg).toContain("graphics-symbol");
        if (kind === "pie" || kind === "donut") {
          expect(svg.match(/aria-roledescription="arc mark"/g)).toHaveLength(2);
          const scene: unknown = view.scenegraph();
          if (!scene || typeof scene !== "object" || !("root" in scene))
            throw new Error("Missing Vega scene root");
          const items: unknown[] = [scene.root];
          let arcs = 0;
          for (const item of items) {
            if (!item || typeof item !== "object") continue;
            if ("items" in item && Array.isArray(item.items)) items.push(...item.items);
            if (!("innerRadius" in item) || !("outerRadius" in item)) continue;
            if (typeof item.innerRadius !== "number" || typeof item.outerRadius !== "number")
              continue;
            expect(item.outerRadius - item.innerRadius).toBeGreaterThan(10);
            arcs += 1;
          }
          expect(arcs).toBe(2);
        }
      } finally {
        view.finalize();
      }
    },
  );
  it.each([320, 900])(
    "renders shared-scale group facets at width %s with stable click identities",
    async (width) => {
      vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: () => "#777777" }));
      const definition = {
        $schema: "https://vega.github.io/schema/vega-lite/v6.4.1.json",
        data: {
          values: [
            { x: 1, y: 1, cluster_id: "one", __mash_row: 7 },
            { x: 8, y: 4, cluster_id: "two", __mash_row: 12 },
          ],
        },
        facet: {
          field: "cluster_id",
          type: "nominal",
          header: { labelExpr: "datum.value === 'one' ? 'Renamed' : datum.value" },
        },
        spec: {
          mark: "point",
          encoding: {
            x: { field: "x", type: "quantitative", axis: null },
            y: { field: "y", type: "quantitative", axis: null },
            color: { field: "cluster_id", type: "nominal", legend: null },
          },
        },
      };
      const themed = themedSpec(definition, host, width, 380, false);
      if (!("facet" in themed)) throw new Error("Expected a Vega-Lite facet chart");
      expect(themed.columns).toBe(width < 560 ? 1 : 2);
      const independent = { scale: { x: "independent", y: "independent" } };
      expect(
        themedSpec({ ...definition, resolve: independent }, host, width, 380, false),
      ).toMatchObject({
        resolve: independent,
      });
      const view = new View(parse(compile(themed).spec, undefined, { ast: true }), {
        expr: expressionInterpreter,
        renderer: "none",
      });
      try {
        await view.runAsync();
        expect(view.data("source_0").map((row) => row.__mash_row)).toEqual([7, 12]);
        const svg = await view.toSVG();
        expect(svg).toContain("Renamed");
        expect(svg).toContain("two");
      } finally {
        view.finalize();
      }
      expect(() =>
        themedSpec(
          { ...definition, spec: { ...definition.spec, data: { values: [] } } },
          host,
          width,
          380,
          false,
        ),
      ).toThrow("shared inline");
      expect(() =>
        parseVegaChart({
          ...definition,
          spec: { ...definition.spec, data: { url: "https://example.com" } },
        }),
      ).toThrow("external");
    },
  );
  it.each(["v5", "v6", "v6.4.1"])(
    "renders %s with interpreted expressions and stable row identities",
    async (version) => {
      vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: () => "" }));
      const definition = parseVegaChart({
        $schema: `https://vega.github.io/schema/vega-lite/${version}.json`,
        data: { values: [{ label: "Tests", value: 3, __mash_row: 7 }] },
        mark: "bar",
        encoding: {
          x: { field: "label", type: "nominal" },
          y: { field: "value", type: "quantitative" },
        },
      });
      if (!definition) throw new Error("Missing test chart");
      const themed = themedSpec(definition, host, 320, 240, false);
      if (!("mark" in themed)) throw new Error("Expected a Vega-Lite unit chart");
      const compiled = compile(themed).spec;
      const view = new View(parse(compiled, undefined, { ast: true }), {
        expr: expressionInterpreter,
        renderer: "none",
      });
      try {
        await view.runAsync();
        expect(view.data("source_0")[0]).toMatchObject({ __mash_row: 7, value: 3 });
        expect(await view.toSVG()).toContain("Tests");
      } finally {
        view.finalize();
      }
    },
  );

  it("rejects unsupported schemas and external data in version six", () => {
    expect(() =>
      parseVegaChart({ $schema: "https://vega.github.io/schema/vega-lite/v7.json" }),
    ).toThrow("supported");
    expect(() =>
      parseVegaChart({
        $schema: "https://vega.github.io/schema/vega-lite/v6.4.1.json",
        data: { url: "https://example.com/data.json" },
      }),
    ).toThrow("external");
  });
});

describe("native Vega word clouds", () => {
  it("preserves measured rows and their click identities through the API boundary", () => {
    expect(parseChart(cloud.visualization)?.type).toBe("wordcloud");
    const result = parseResult({
      ...cloud,
      truncated: false,
      provenance: {
        sql: "select term, weight from terms",
        parameters: {},
        source_revision: "fixture",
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
    expect(chart.data).toEqual(spec.data);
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
