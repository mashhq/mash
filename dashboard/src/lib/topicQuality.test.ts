import { describe, expect, it } from "vitest";
import { themeFixture } from "../demo/themes";
import { list, object } from "./insights";
import { defaultThemeControls, parseThemeControls } from "./themeControls";
import { parsePreparation, parseQualification, parseTopicMerges } from "./themeMetadata";
import { defaultThemeOptions, themePython } from "./themeScope";
import { parseThemeOptions, parseThemeResult } from "./themes";

const options = { ...defaultThemeOptions(), unit: "turn" as const, selection: {} };
const now = Date.parse("2026-12-05T12:00:00Z");

describe("Topic quality wire metadata", () => {
  it("preserves quality settings and includes them in reproducible Python", () => {
    const controls = {
      ...defaultThemeControls(),
      acknowledgement_mode: "context" as const,
      keyword_diversity: 0.7,
      qualification: { ...defaultThemeControls().qualification, min_units: 3 },
    };
    expect(parseThemeControls(JSON.parse(JSON.stringify(controls)))).toEqual(controls);
    expect(parseThemeOptions({ ...options, controls }).controls).toEqual(controls);
    const result = parseThemeResult(themeFixture({ ...options, controls }, now));
    const code = themePython(result, false);
    expect(code).toContain('acknowledgement_mode="context"');
    expect(code).toContain("keyword_diversity=0.7");
    expect(code).toContain('"min_units": 3');
    expect(() => parseThemeOptions({ ...options, unit: "chat", controls })).toThrow("by turn");
  });
  it.each([
    { acknowledgement_mode: "unknown" },
    { acknowledgement_mode: null },
    { keyword_diversity: -0.1 },
    { keyword_diversity: 1.1 },
    { keyword_diversity: null },
    { keyword_diversity: true },
    { keyword_diversity: Number.NaN },
    { qualification: { min_units: 0 } },
    { qualification: { min_units: 100001 } },
  ])("rejects invalid quality setting %j", (controls) => {
    expect(() => parseThemeControls(controls)).toThrow();
  });
  it("defaults legacy evidence and preserves derived topic provenance", () => {
    const raw = themeFixture(options, now);
    const legacy = parseThemeResult(raw);
    expect(legacy.acknowledgement_excluded).toEqual([]);
    expect(legacy.provenance.topic_merges).toEqual([]);
    expect(legacy.coverage.acknowledgement_excluded_units).toBe(0);
    const first = object(list(raw.units)[0]);
    const context = { source_id: "demo-laptop", chat_id: "source-chat", turn_id: "prior-turn" };
    const excluded = { ...first, project: "mash", project_known: true, context_refs: [context] };
    const merge = {
      parent_run_id: "original",
      topic_ids: ["topic-1", "topic-2"],
      merged_topic_id: "merged",
      label: "Installation",
      score_aggregation: "sum",
      term_aggregation: "support_weighted_stored_terms",
    };
    const result = parseThemeResult({
      ...raw,
      topics: list(raw.topics).map((value) => ({
        ...object(value),
        term_basis: "merged_stored_terms",
      })),
      coverage: { ...object(raw.coverage), acknowledgement_excluded_units: 1 },
      acknowledgement_excluded: [excluded],
      preparation_changes: {
        acknowledgement_messages: 1,
        contextualized_units: 2,
        context_unavailable_units: 3,
      },
      provenance: { ...object(raw.provenance), topic_merges: [merge] },
    });
    expect(result.acknowledgement_excluded[0]).toMatchObject({
      ref: first.ref,
      project: "mash",
      project_known: true,
      context_refs: [context],
    });
    expect(result.provenance.topic_merges).toEqual([merge]);
    expect(result.summaries.every((topic) => topic.term_basis === "merged_stored_terms")).toBe(
      true,
    );
    expect(result.preparation_changes).toMatchObject({
      acknowledgement_messages: 1,
      contextualized_units: 2,
      context_unavailable_units: 3,
    });
    expect(result.coverage.acknowledgement_excluded_units).toBe(1);
  });
  it("preserves incomplete project evidence and the minimum-unit qualification reason", () => {
    const value = {
      status: "excluded",
      chats: 1,
      days: 1,
      projects: 0,
      units: 2,
      threshold: 0.2,
      reasons: ["min_units"],
      projects_complete: false,
    };
    expect(parseQualification(value)).toEqual(value);
    const { projects_complete: _, ...legacy } = value;
    expect(parseQualification(legacy)?.projects_complete).toBe(true);
    expect(() => parseQualification({ ...value, projects_complete: null })).toThrow();
  });
  it.each(["acknowledgement_messages", "contextualized_units", "context_unavailable_units"])(
    "validates %s counts",
    (field) => {
      for (const invalid of [-1, 0.1, null, true, "1", Number.MAX_SAFE_INTEGER + 1])
        expect(() => parsePreparation({ [field]: invalid })).toThrow();
      expect(
        parsePreparation({ [field]: 3 })[field as keyof ReturnType<typeof parsePreparation>],
      ).toBe(3);
    },
  );
  it("rejects unsupported merge operations", () => {
    expect(() => parseTopicMerges([{ score_aggregation: "average" }])).toThrow();
    expect(() =>
      parseTopicMerges([{ score_aggregation: "sum", term_aggregation: "refit" }]),
    ).toThrow();
  });
});
