import { describe, expect, it } from "vitest";
import { themeCatalogFixture, themeFixture } from "../demo/themes";
import { list, object } from "./insights";
import { defaultThemeControls, defaultThemePresentation } from "./themeControls";
import { presentThemes } from "./themePresentation";
import { defaultThemeOptions, themePython } from "./themeScope";
import { parseThemeOptions, parseThemeResult, type ThemeOptions } from "./themes";

const now = Date.parse("2026-12-04T12:00:00Z");
const options: ThemeOptions = {
  ...defaultThemeOptions(),
  topic_count: "auto",
  selection: {},
  controls: { ...defaultThemeControls(), topic_algorithm: "bertopic" },
};

describe("BERTopic assignments", () => {
  it("round trips automatic and fixed counts while preserving old defaults", () => {
    expect(parseThemeOptions(options).topic_count).toBe("auto");
    expect(parseThemeOptions({ ...options, topic_count: 3 }).topic_count).toBe(3);
    expect(defaultThemeOptions()).toMatchObject({
      topic_count: 8,
      controls: { topic_algorithm: "nmf" },
    });
    expect(() => parseThemeOptions({ ...defaultThemeOptions(), topic_count: "auto" })).toThrow(
      "theme count",
    );
    for (const topic_count of [0, 51, 1.5, "other"])
      expect(() => parseThemeOptions({ ...options, topic_count })).toThrow();
  });

  it("uses exclusive assignments, integer counts and explicit unassigned evidence", () => {
    const raw = themeFixture(options, now);
    const result = parseThemeResult(raw);
    expect(result.score_kind).toBe("assignment");
    const vectors = Object.values(object(raw.topic_weights)).map(list);
    for (let index = 0; index < result.coverage.analysed_units; index++) {
      const weights = vectors.map((vector) => vector[index]);
      expect(weights.every((weight) => weight === 0 || weight === 1)).toBe(true);
      expect(weights.filter((weight) => weight === 1).length).toBeLessThanOrEqual(1);
    }
    for (const topic of result.summaries) {
      expect(Number.isInteger(topic.value)).toBe(true);
      expect(topic.value).toBe(result.memberships[topic.id]?.length);
    }
    expect(result.memberships.unclassified?.length).toBeGreaterThan(0);
    expect(result.coverage.unclassified_units).toBe(result.memberships.unclassified?.length);
    const displayed = presentThemes(result, { ...defaultThemePresentation(), show_excluded: true });
    expect(displayed.charts.timeline?.columns.at(-1)?.name).toBe("matched_units");
    expect(displayed.charts.timeline?.rows.every((row) => Number.isInteger(row.at(-1)))).toBe(true);
    const python = themePython(result, false);
    expect(python).toContain('topic_count="auto"');
    expect(python).toContain('topic_algorithm="bertopic"');
    expect(python).toContain("insights.LocalEmbeddings");
    expect(python).toContain('y="matched_units"');
  });

  it("rejects fractional assignment scores and supports a truthful no-groups result", () => {
    const raw = themeFixture(options, now);
    const units = list(raw.units);
    expect(() =>
      parseThemeResult({ ...raw, topic_weights: { "group-0": units.map(() => 0.5) } }),
    ).toThrow("assignment");
    const empty = parseThemeResult({
      ...raw,
      topics: [],
      topic_weights: {},
      unclassified: units,
      charts: {},
    });
    expect(empty.summaries).toEqual([]);
    expect(empty.memberships.unclassified).toHaveLength(units.length);
  });

  it("guides small automatic selections toward a fixed count", () => {
    const chat = themeCatalogFixture(now).chats[0];
    if (!chat) throw new Error("Missing fixture chat");
    const selection = { chats: [{ source_id: chat.source_id, chat_id: chat.id }] };
    expect(() => themeFixture({ ...options, selection }, now)).toThrow("at least 5 usable");
    const result = parseThemeResult(themeFixture({ ...options, topic_count: 1, selection }, now));
    expect(result.summaries).toHaveLength(1);
    expect(result.summaries[0]?.value).toBe(1);
    expect(result.memberships.unclassified).toBeUndefined();
  });

  it("keeps grouping independent of the selected topic method", () => {
    const result = parseThemeResult(themeFixture({ ...options, action: "clusters" }, now));
    expect(result.kind).toBe("clusters");
    expect(result.score_kind).toBe("mixture");
    expect(result.summaries.every((group) => group.signature?.startsWith("demo-clusters-"))).toBe(
      true,
    );
  });
});
