import { describe, expect, it } from "vitest";
import { demoPlan } from "../demo/questionAnswer";
import {
  budgetLine,
  changeQuestionPeriod,
  insertChart,
  insertQuestion,
  monthDefinition,
  moveSection,
  type ReportDefinition,
} from "./reportDocuments";
import type { Wire } from "./routes";

function chart(): Wire["Saved"] {
  return {
    id: "a".repeat(32),
    revision: 3,
    format_version: 1,
    created_at: "2026-11-01",
    updated_at: "2026-12-01",
    needs_refresh: false,
    definition: {
      name: "Prompts",
      collection: "Work",
      sql: "SELECT count(*) FROM messages",
      nodes: ["daikon"],
      parameters: {},
      time_zone: "UTC",
      refresh: "manual",
      show_legend: true,
      analysis_presentation: {
        labels: [],
        show_excluded: false,
        show_ungrouped: true,
        word_colors: [],
        wordcloud_color_mode: "single",
      },
    },
  };
}

describe("report contents", () => {
  it("pins the selected chart revision and definition without sharing mutable chart settings", () => {
    const saved = chart();
    const original = monthDefinition("Europe/Berlin");
    const report = insertChart(original, saved);
    saved.definition.name = "Changed chart";
    saved.definition.nodes?.push("other");
    const inserted = report.sections.at(-1);
    expect(inserted).toMatchObject({
      type: "chart",
      chart_id: saved.id,
      chart_revision: 3,
      definition: { name: "Prompts", nodes: ["daikon"] },
    });
    expect(original.sections).toHaveLength(14);
    expect(report.scope).toEqual(original.scope);
    expect(report.period).toEqual(original.period);
    const again = insertChart(report, saved);
    expect(again.sections.at(-1)?.id).not.toBe(inserted?.id);
  });

  it("reorders sections without changing their scope, contents, or stable identity", () => {
    const original = monthDefinition("Europe/Berlin");
    const moved = moveSection(original, "summary", 1);
    expect(moved.sections.slice(0, 2).map((section) => section.id)).toEqual(["numbers", "summary"]);
    expect(moved.sections[1]).toEqual(original.sections[0]);
    expect(moved.scope).toEqual(original.scope);
    expect(moved.period).toEqual({ mode: "month", month: null, offset: -1 });
    expect(moveSection(original, "summary", -1)).toBe(original);
    expect(moveSection(original, "missing", 1)).toBe(original);
  });
});

describe("own questions", () => {
  it("changes only the question period and discards date-specific plans", () => {
    const definition: ReportDefinition = {
      ...monthDefinition("UTC"),
      sections: [
        {
          type: "question",
          id: "ever",
          question: "Did we ever discuss storage?",
          period: "report",
          enabled: true,
          width: "wide",
          plan: demoPlan,
          planned_at: "2026-12-01T00:00:00Z",
        },
      ],
    };
    const unchanged = changeQuestionPeriod(definition, "ever", "report");
    expect(unchanged.sections[0]).toBe(definition.sections[0]);
    const changed = changeQuestionPeriod(definition, "ever", "all_history");
    expect(changed.scope).toEqual(definition.scope);
    expect(changed.period).toEqual(definition.period);
    expect(changed.sections[0]).toMatchObject({ period: "all_history" });
    expect(changed.sections[0]).not.toHaveProperty("plan");
    expect(changed.sections[0]).not.toHaveProperty("planned_at");
    expect(definition.sections[0]).toHaveProperty("plan");
  });

  it("adds a wide question section with a fresh id and no plan yet", () => {
    const definition = insertQuestion(
      monthDefinition("UTC"),
      "  What tech stacks do I lean towards? ",
    );
    const added = definition.sections.at(-1);
    expect(added).toMatchObject({
      type: "question",
      question: "What tech stacks do I lean towards?",
      enabled: true,
      width: "wide",
    });
    expect(added?.id).toMatch(/^question-[0-9a-f]{32}$/);
    expect(added && "plan" in added).toBe(false);
  });

  it("says what reading chats would test, read and cost at most", () => {
    const budget = {
      candidates: 230,
      candidate_chats: 61,
      seeds: ["notes", "search"],
      chapters: 24,
      likely_tokens: 84_000,
      max_tokens: 340_000,
      likely_cost_usd: 0.004,
      max_cost_usd: 0.12,
      token: "t",
    };
    expect(budgetLine(budget)).toBe(
      "A model would test 230 candidate chapters in 61 chats (from notes, search) and read up to 24 chapters: likely under one cent, at most about US$0.12.",
    );
    expect(budgetLine({ ...budget, likely_cost_usd: null, max_cost_usd: null })).toContain(
      `at most ${(340_000).toLocaleString()}`,
    );
    expect(budgetLine({ ...budget, chapters: 0 })).not.toContain("read up to");
  });
});
