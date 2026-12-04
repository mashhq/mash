import { describe, expect, it } from "vitest";
import { themeCloudFixture, themeTerms } from "../demo/themeClouds";
import { themeFixture } from "../demo/themes";
import { wordcloudPalette } from "../theme/wordcloud";
import { list, object } from "./insights";
import {
  defaultThemeControls,
  defaultThemePresentation,
  parseThemePresentation,
} from "./themeControls";
import { presentThemes } from "./themePresentation";
import { defaultThemeOptions, sameThemeOptions, themePython } from "./themeScope";
import { parseThemeResult } from "./themes";
import { colorWordcloud } from "./themeWordcloud";
import { parseVegaChart } from "./vegaChart";

const options = defaultThemeOptions();
const spec = parseVegaChart(
  themeCloudFixture({ id: "topic", label: "Tests", terms: themeTerms(0) }).vega,
);
function words(value: ReturnType<typeof colorWordcloud>) {
  return list(object(list(value?.data)[0]).values).map(object);
}

describe("word-cloud presentation", () => {
  it("loads legacy defaults and preserves exact terms and hex case", () => {
    expect(parseThemePresentation({})).toEqual(defaultThemePresentation());
    const word_colors = [
      { term: "Test", color: "#aBc123" },
      { term: "test", color: "#ABCDEF" },
    ];
    expect(parseThemePresentation({ word_colors }).word_colors).toEqual(word_colors);
    const term = "😀".repeat(200);
    expect(
      parseThemePresentation({ word_colors: [{ term, color: "#123456" }] }).word_colors[0]?.term,
    ).toBe(term);
  });
  it.each([
    { wordcloud_color_mode: "rainbow" },
    { word_colors: [{ term: " ", color: "#123456" }] },
    { word_colors: [{ term: "😀".repeat(201), color: "#123456" }] },
    { word_colors: [{ term: "test", color: "#abc" }] },
    { word_colors: [{ term: "test", color: "#123456\n" }] },
    { word_colors: [{ term: "test", color: "red" }] },
    { word_colors: [{ term: "test", color: "#12345678" }] },
    { word_colors: [{ term: "test", color: "url(https://example.com)" }] },
    {
      word_colors: [
        { term: "test", color: "#123456" },
        { term: "test", color: "#abcdef" },
      ],
    },
    {
      word_colors: Array.from({ length: 101 }, (_, index) => ({
        term: String(index),
        color: "#123456",
      })),
    },
  ])("rejects unsafe or ambiguous presentation %j", (value) => {
    expect(() => parseThemePresentation(value)).toThrow();
  });
  it("cycles the palette and applies exact overrides before the chart accent", () => {
    const presentation = parseThemePresentation({
      wordcloud_color_mode: "multicolor",
      word_colors: [
        { term: "tests", color: "#ABC123" },
        { term: "Reliability", color: "#ABC456" },
      ],
    });
    const colored = colorWordcloud(spec, presentation);
    expect(words(colored)[0]?.__mash_color).toBe("#ABC123");
    expect(words(colored)[1]?.__mash_color).toBe(wordcloudPalette[1]);
    expect(words(colored)[8]?.__mash_color).toBe(wordcloudPalette[0]);
    expect(words(colored).map(({ __mash_color: _color, ...row }) => row)).toEqual(words(spec));
    const fill = object(object(object(list(colored?.marks)[0]).encode).update).fill;
    expect(object(fill).signal).toMatch(/^datum\.__mash_color \|\|/);
    expect(words(colorWordcloud(colored, defaultThemePresentation()))).toEqual(words(spec));
    expect(words(spec).every((word) => word.__mash_color === undefined)).toBe(true);
  });
  it("keeps measurements and export provenance while applying single-color overrides", () => {
    const result = parseThemeResult(themeFixture(options, Date.parse("2026-12-03T12:00:00Z")));
    const presentation = parseThemePresentation({
      word_colors: [{ term: "tests", color: "#ABC123" }],
    });
    const colored = presentThemes(result, presentation);
    const id = Object.keys(result.charts).find((key) => key.startsWith("wordcloud:"));
    if (!id) throw new Error("Missing fixture cloud");
    expect(colored.charts[id]?.rows).toEqual(result.charts[id]?.rows);
    expect(colored.all_memberships).toBe(result.all_memberships);
    expect(colored.charts[id]?.provenance?.presentation).toEqual(presentation);
    expect(words(colored.charts[id]?.vega ?? null)[0]?.__mash_color).toBe("#ABC123");
    expect(words(colored.charts[id]?.vega ?? null)[1]?.__mash_color).toBeUndefined();
    expect(themePython(result, false, presentation)).toContain(
      '"word_colors": [{"term": "tests", "color": "#ABC123"}]',
    );
  });
  it("recognizes unchanged default analytical settings without refitting", () => {
    expect(
      sameThemeOptions(options, {
        ...options,
        controls: { ...defaultThemeControls(), ...options.controls },
        sample_size: null,
      }),
    ).toBe(true);
    expect(
      sameThemeOptions(options, {
        ...options,
        controls: { ...defaultThemeControls(), exclude_subagents: true },
      }),
    ).toBe(false);
    expect(
      sameThemeOptions(
        { ...options, group_count: 3 },
        {
          ...options,
          group_count: 3,
          controls: { ...defaultThemeControls(), ...options.controls, cluster_algorithm: "kmeans" },
        },
      ),
    ).toBe(true);
  });
});
