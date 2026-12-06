import { describe, expect, it } from "vitest";
import { chats } from "../demo/history";
import { insightDemo } from "../demo/insights";
import { usageFixture } from "../demo/usage";
import { parseBuilderResult } from "./insightBuilder";
import type { InsightFilters } from "./insightQueries";
import { parseResult } from "./insights";
import { usageEvidenceLimit, usageEvidenceQuery, usageQuery, usageQuestions } from "./usageQueries";

const filters: InsightFilters = {
  since: "2026-03-29",
  until: "2026-03-29",
  project: "",
  agent: "",
  machine: "",
};
const now = Date.parse("2026-03-29T12:00:00Z");
const all = { ...filters, since: "", until: "" };

describe("linked usage query scope", () => {
  it("uses the same UTC half-open message scope for every question and its evidence", () => {
    const selected = {
      ...filters,
      project: "/work/example",
      agent: "claude-code",
      machine: "laptop",
    };
    for (const { id } of usageQuestions) {
      const query = usageQuery(id, selected);
      const evidence = usageEvidenceQuery(id, selected);
      expect(query.nodes).toEqual(["laptop"]);
      expect(query.selection).toEqual({
        start: Date.parse("2026-03-29T00:00:00Z"),
        end: Date.parse("2026-03-30T00:00:00Z"),
        projects: ["/work/example"],
        agents: ["claude-code"],
      });
      expect(evidence.selection).toEqual(query.selection);
      expect(evidence.nodes).toEqual(query.nodes);
      expect(evidence.evidence?.limit).toBe(usageEvidenceLimit);
      expect(query).not.toHaveProperty("sql");
      expect(evidence).not.toHaveProperty("sql");
      expect(evidence).not.toHaveProperty("group_by");
      expect(evidence).not.toHaveProperty("order_by");
      expect(evidence.measures).toHaveLength(1);
    }
  });

  it("rejects invalid calendar dates, reversed periods and unknown agents", () => {
    expect(() => usageQuery("usage", { ...filters, since: "2026-02-31" })).toThrow("valid date");
    expect(() => usageQuery("usage", { ...filters, since: "2026-03-30" })).toThrow("first day");
    expect(() => usageQuery("usage", { ...filters, agent: "unrecognized" })).toThrow("agent");
    expect(usageQuery("usage", all).selection).toEqual({});
  });

  it("uses server-owned measures and preserves chart output names and evidence eligibility", () => {
    expect(usageQuery("usage", all).measures).toEqual([{ name: "prompts" }]);
    expect(usageQuery("usage", all).group_by).toEqual([
      { kind: "time", field: "created_at", bucket: "day", timezone: "UTC", alias: "day" },
      "agent",
      "machine",
    ]);
    expect(usageQuery("models", all)).toMatchObject({
      measures: [{ name: "model_messages", alias: "messages" }],
      group_by: ["model", "agent", "missing_model"],
      select: ["model", "agent", "messages", "missing_model"],
    });
    expect(usageQuery("responses", all).measures).toEqual([
      { name: "responses" },
      { name: "response_characters_mean", alias: "mean_characters" },
    ]);
    expect(usageQuery("turns", all).measures).toEqual([
      { name: "turns" },
      { name: "timed_turns" },
      { name: "turn_duration_mean_seconds", alias: "mean_seconds" },
      { name: "turn_duration_p95_seconds", alias: "p95_seconds" },
    ]);
    expect(usageQuery("tools", all).measures).toEqual([
      { name: "tool_calls", alias: "calls" },
      { name: "measured_tool_calls", alias: "measured_calls" },
      { name: "tool_duration_mean_ms", alias: "mean_ms" },
      { name: "tool_duration_p95_ms", alias: "p95_ms" },
    ]);
    expect(usageQuery("tools", all).group_by).toEqual(["project", "tool_name"]);
    expect(usageEvidenceQuery("turns", all).measures).toEqual([
      { name: "turn_duration_mean_seconds", alias: "mean_seconds" },
    ]);
    expect(usageEvidenceQuery("tools", all).measures).toEqual([
      { name: "tool_duration_mean_ms", alias: "mean_ms" },
    ]);
    expect(usageEvidenceQuery("models", all).evidence?.measures).toEqual(["messages"]);
  });

  it("splits sessions after a strict thirty-minute gap and includes zero and overflow bins", () => {
    const query = usageQuery("sessions", all);
    expect(query.session).toEqual({ idle_minutes: 30 });
    expect(query.group_by).toEqual([
      {
        kind: "duration",
        field: "elapsed_minutes",
        boundaries: [0, 5, 15, 30, 60, 120, 240],
        alias: "bin",
      },
      "agent",
    ]);
    expect(usageEvidenceQuery("sessions", all).session).toEqual(query.session);
  });
});

describe("usage demo evidence", () => {
  it("uses fixture dialogue prompts and returns matching canonical chat references", () => {
    const result = usageFixture("usage", all, now);
    const prompts = result.rows.reduce((total, row) => total + Number(row[3]), 0);
    const expected = chats.reduce(
      (total, chat) =>
        total +
        chat.messages.filter((message) => message.role === "user" && message.content.trim()).length,
      0,
    );
    expect(prompts).toBe(expected);
    const reply = insightDemo(
      "/api/insights/builder/query",
      { request: usageEvidenceQuery("usage", all) },
      now,
    );
    expect(reply.status).toBe(200);
    const evidence = parseBuilderResult(reply.body).result;
    expect(evidence.rows.reduce((total, row) => total + Number(row[6]), 0)).toBe(prompts);
    for (const row of evidence.rows) {
      expect(chats.some((chat) => chat.id === row[1] && chat.machine === row[2])).toBe(true);
      expect(row[0]).toBe(`demo-${row[2]}`);
    }
  });

  it("applies project, agent, machine and date selections in the actual demo endpoint", () => {
    const chat = chats[0];
    if (!chat) throw new Error("The demo needs a chat.");
    const selected = {
      ...filters,
      project: chat.project,
      agent: chat.agent,
      machine: chat.machine,
    };
    const reply = insightDemo(
      "/api/insights/builder/query",
      { request: usageQuery("usage", selected) },
      now,
    );
    expect(reply.status).toBe(200);
    const result = parseBuilderResult(reply.body).result;
    expect(result.rows.length).toBeGreaterThan(0);
    expect(
      result.rows.every(
        (row) => row[0] === "2026-03-29" && row[1] === chat.agent && row[2] === chat.machine,
      ),
    ).toBe(true);
    expect(result.provenance.sources.map((source) => source.node)).toEqual([chat.machine]);
    expect(usageFixture("usage", { ...all, since: "2099-01-01" }, now).rows).toEqual([]);
  });

  it("includes prompts after midnight from a conversation that began the previous day", () => {
    const chat = chats.find((chat) => chat.id === "mobile-keychain-follow-up");
    if (!chat) throw new Error("The demo needs a chat.");
    const crossingMidnight = Date.parse("2026-03-29T00:07:00Z") + chat.daysAgo * 86_400_000;
    const selected = {
      ...filters,
      project: chat.project,
      agent: chat.agent,
      machine: chat.machine,
    };
    const reply = insightDemo(
      "/api/insights/builder/query",
      { request: usageEvidenceQuery("usage", selected) },
      crossingMidnight,
    );
    const evidence = parseBuilderResult(reply.body).result;
    const row = evidence.rows.find((row) => row[1] === chat.id);
    expect(row?.[6]).toBe(1);
    expect(row?.[7]).toBe("2026-03-29T00:03:00.000Z");
  });

  it("exposes unknown models and missing timing denominators without inventing zero durations", () => {
    const models = usageFixture("models", all, now);
    expect(models.rows.some((row) => row[0] === "Unknown model" && row[3] === true)).toBe(true);
    const tools = usageFixture("tools", all, now);
    expect(tools.rows.some((row) => Number(row[2]) > Number(row[3]))).toBe(true);
    expect(
      tools.rows.filter((row) => row[3] === 0).every((row) => row[4] === null && row[5] === null),
    ).toBe(true);
    for (const { id } of usageQuestions)
      expect(() => parseResult(usageFixture(id, all, now))).not.toThrow();
  });
});
