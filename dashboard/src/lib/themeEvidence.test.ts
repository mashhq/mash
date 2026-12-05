import { describe, expect, it } from "vitest";
import { themeFixture } from "../demo/themes";
import { list, object } from "./insights";
import { defaultThemePresentation } from "./themeControls";
import { parsePreparation } from "./themeMetadata";
import { presentThemes } from "./themePresentation";
import { defaultThemeOptions } from "./themeScope";
import { parseThemeResult, supportingExamples } from "./themes";

const options = { ...defaultThemeOptions(), selection: {} };
const now = Date.parse("2026-12-03T12:00:00Z");

describe("Theme supporting examples", () => {
  it("retains representative order independently of full membership scores", () => {
    const raw = themeFixture(options, now);
    const original = parseThemeResult(raw);
    const first = original.summaries[0];
    if (!first) throw new Error("Missing fixture topic");
    const members = original.memberships[first.id] ?? [];
    const chosen = members.slice(-3).reverse();
    const result = parseThemeResult({
      ...raw,
      topics: list(raw.topics).map((topic) => ({
        ...object(topic),
        representative_units: chosen.map((member) => member.ref),
      })),
    });
    expect(supportingExamples(result, first.id)).toEqual(chosen);
    expect(result.memberships).toEqual(original.memberships);
    expect(result.all_memberships).toEqual(original.all_memberships);
  });
  it("distinguishes explicit no examples from older results without representatives", () => {
    const raw = themeFixture(options, now);
    for (const explicit of [false, true]) {
      const result = parseThemeResult({
        ...raw,
        topics: list(raw.topics).map((topic) => {
          const entry = { ...object(topic) };
          if (explicit) entry.representative_units = [];
          else delete entry.representative_units;
          return entry;
        }),
      });
      for (const summary of result.summaries)
        expect(supportingExamples(result, summary.id)).toEqual(
          explicit ? [] : result.memberships[summary.id]?.slice(0, 3),
        );
    }
  });
  it("checks source, chat and turn identity, qualification and duplicates", () => {
    const result = parseThemeResult(themeFixture({ ...options, unit: "turn" }, now));
    const first = result.summaries[0];
    if (!first) throw new Error("Missing fixture topic");
    const member = result.memberships[first.id]?.[1];
    if (!member) throw new Error("Missing fixture member");
    const summary = {
      ...first,
      representative_units: [
        { ...member.ref, source_id: "other-source" },
        { ...member.ref, chat_id: "other-chat" },
        { ...member.ref, turn_id: "other-turn" },
        member.ref,
        member.ref,
      ],
    };
    expect(supportingExamples({ ...result, summaries: [summary] }, first.id)).toEqual([member]);
    expect(
      supportingExamples({ ...result, summaries: [summary], memberships: {} }, first.id),
    ).toEqual([]);
    const excluded = {
      ...result,
      summaries: [
        {
          ...summary,
          qualification: {
            status: "excluded" as const,
            chats: 1,
            days: 1,
            projects: 1,
            projects_complete: true,
            units: 1,
            threshold: 0.3,
            reasons: ["min_chats" as const],
          },
        },
      ],
    };
    expect(
      supportingExamples(presentThemes(excluded, defaultThemePresentation()), first.id),
    ).toEqual([]);
    expect(
      supportingExamples(
        presentThemes(excluded, { ...defaultThemePresentation(), show_excluded: true }),
        first.id,
      ),
    ).toEqual([member]);
  });
  it("rejects malformed representatives at the API boundary", () => {
    const raw = themeFixture(options, now);
    expect(() =>
      parseThemeResult({
        ...raw,
        topics: list(raw.topics).map((topic) => ({ ...object(topic), representative_units: null })),
      }),
    ).toThrow();
  });
});

describe("Runtime-notice removal metadata", () => {
  it("defaults older counts to zero and preserves reported removals", () => {
    expect(parsePreparation(undefined).runtime_notices).toBe(0);
    expect(parsePreparation({ runtime_notices: 4 }).runtime_notices).toBe(4);
  });
  it.each([-1, 0.5, "2", null, Number.POSITIVE_INFINITY])(
    "rejects malformed counts %s",
    (value) => {
      expect(() => parsePreparation({ runtime_notices: value })).toThrow();
    },
  );
});
