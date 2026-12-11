import { describe, expect, it } from "vitest";
import { cloudPhrases } from "../stories/wordcloudFixture";
import { wordcloudPalette } from "../theme/wordcloud";
import type { ChartSpec } from "./insights";
import { defaultThemePresentation } from "./themeControls";
import { cloudSizes, cloudWords, listWords } from "./wordcloud";

const columns = [{ name: "topic_id" }, { name: "term" }, { name: "weight" }];
const hint: ChartSpec = { type: "wordcloud", x: "term", y: "weight", color: null, title: null };
const rows = [
  ["t", "tests", 0.9],
  ["t", "fixtures", 0.5],
  ["t", "", 0.4],
  ["t", "flaky", 0],
  ["t", "ci", 0.2],
];

describe("a cloud's words", () => {
  it("read text and weight from the hint's fields, leaving out unusable rows", () => {
    const words = cloudWords(columns, rows, hint);
    expect(words.map((word) => [word.text, word.weight, word.row])).toEqual([
      ["tests", 0.9, 0],
      ["fixtures", 0.5, 1],
      ["ci", 0.2, 4],
    ]);
    expect(words.every((word) => word.color === null)).toBe(true);
    expect(cloudWords(columns, rows, { ...hint, y: "missing" })).toEqual([]);
  });

  it("keep their row identities", () => {
    expect(
      cloudWords(columns, rows, hint, null, [7, 8, 9, 10, 11]).map((word) => word.row),
    ).toEqual([7, 8, 11]);
  });

  it("take the reader's word colours first, then the multicolour palette", () => {
    const presentation = {
      ...defaultThemePresentation(),
      wordcloud_color_mode: "multicolor" as const,
      word_colors: [{ term: "fixtures", color: "#ABC123" }],
    };
    expect(cloudWords(columns, rows, hint, presentation).map((word) => word.color)).toEqual([
      wordcloudPalette[0],
      "#ABC123",
      wordcloudPalette[4],
    ]);
    const single = { ...presentation, wordcloud_color_mode: "single" as const };
    expect(cloudWords(columns, rows, hint, single).map((word) => word.color)).toEqual([
      null,
      "#ABC123",
      null,
    ]);
  });

  it("are coloured by series when the hint names a colour field", () => {
    const words = cloudWords(columns, [...rows, ["u", "deploys", 0.3]], {
      ...hint,
      color: "topic_id",
      color_domain: ["u"],
    });
    expect(words.map((word) => word.color)).toEqual([
      "var(--chart-2)",
      "var(--chart-2)",
      "var(--chart-2)",
      "var(--chart-1)",
    ]);
  });

  it("stop at the service's bound of 25", () => {
    const many = Array.from({ length: 40 }, (_, index) => ["t", `term ${index}`, 40 - index]);
    expect(cloudWords(columns, many, hint)).toHaveLength(25);
  });
});

describe("a cloud's sizes", () => {
  const words = cloudWords(
    columns,
    cloudPhrases.map((term, index) => ["t", term, cloudPhrases.length - index]),
    hint,
  );

  it("run from 10 px by the square root of weight, largest for the heaviest", () => {
    const size = cloudSizes(words, 640, 330);
    const sizes = words.map((word) => size(word.weight));
    expect(sizes).toEqual([...sizes].sort((a, b) => b - a));
    expect(Math.min(...sizes)).toBeGreaterThan(10);
    expect(Math.max(...sizes)).toBeLessThanOrEqual(48);
  });

  it("shrink to fit the longest label on a phone, never below 12 px for the largest", () => {
    const wide = cloudSizes(words, 1000, 330);
    const narrow = cloudSizes(words, 300, 330);
    const heaviest = words[0]?.weight ?? 1;
    expect(narrow(heaviest)).toBeLessThan(wide(heaviest));
    expect(cloudSizes(words, 40, 108)(heaviest)).toBe(12);
  });

  it("list every word heaviest first, cut to the width, when the cloud cannot be packed", () => {
    const long = words.map((word) => ({ ...word, text: `${word.text} ${"x".repeat(80)}` }));
    const listed = listWords([...long].reverse(), 320, (text, size) => text.length * size * 0.5);
    expect(listed.words.map((word) => word.text)).toEqual(long.map((word) => word.text));
    expect(listed.words.every((word) => word.shown.endsWith("…"))).toBe(true);
    expect(listed.notice[0]).toBe("Cloud could not fit every term.");
    expect(listWords(long, 200, () => 0).notice[0]).toBe("Cloud did not fit.");
    expect(listed.height).toBe(16 + 2 * 15 + 25 * 38);
  });
});
