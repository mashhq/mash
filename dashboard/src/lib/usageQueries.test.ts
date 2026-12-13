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
  it("keeps the same named exporter in measures and their evidence", () => {
    const selected = { ...all, agent: "custom:reference" };
    const query = usageQuery("usage", selected, "UTC");
    const evidence = usageEvidenceQuery("usage", selected, "UTC");
    expect(query.selection).toEqual({ agents: ["custom"], exporters: ["reference"] });
    expect(evidence.selection).toEqual(query.selection);
  });
  it("uses the same half-open message scope for every question and its evidence", () => {
    const selected = {
      ...filters,
      project: "/work/example",
      agent: "claude-code",
      machine: "laptop",
    };
    for (const { id } of usageQuestions) {
      const query = usageQuery(id, selected, "UTC");
      const evidence = usageEvidenceQuery(id, selected, "UTC");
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

  it("runs the period from midnight to midnight in the home time zone and buckets days there", () => {
    const newYork = "America/New_York";
    // 1 November 2026 has 25 hours in New York, 8 March has 23.
    const autumn = usageQuery(
      "usage",
      { ...all, since: "2026-11-01", until: "2026-11-01" },
      newYork,
    );
    expect(autumn.selection).toEqual({
      start: Date.parse("2026-11-01T04:00:00Z"),
      end: Date.parse("2026-11-02T05:00:00Z"),
    });
    const spring = usageQuery(
      "usage",
      { ...all, since: "2026-03-07", until: "2026-03-08" },
      newYork,
    );
    expect(spring.selection).toEqual({
      start: Date.parse("2026-03-07T05:00:00Z"),
      end: Date.parse("2026-03-09T04:00:00Z"),
    });
    expect(autumn.group_by?.[0]).toEqual({
      kind: "time",
      field: "created_at",
      bucket: "day",
      timezone: newYork,
      alias: "day",
    });
    // Half an hour off the hour: India's day begins at 18:30 UTC the day before.
    const india = { ...all, since: "2026-11-10", until: "2026-11-10" };
    for (const { id } of usageQuestions) {
      const query = usageQuery(id, india, "Asia/Kolkata");
      expect(query.selection).toEqual({
        start: Date.parse("2026-11-09T18:30:00Z"),
        end: Date.parse("2026-11-10T18:30:00Z"),
      });
      expect(usageEvidenceQuery(id, india, "Asia/Kolkata").selection).toEqual(query.selection);
    }
  });

  it("buckets the demo's prompts by the day of the zone a request names", () => {
    const utc = usageFixture("usage", all, now);
    const reply = insightDemo(
      "/api/insights/builder/query",
      { request: usageQuery("usage", all, "Pacific/Kiritimati") },
      now,
    );
    expect(reply.status).toBe(200);
    const ahead = parseBuilderResult(reply.body).result;
    const total = (rows: typeof utc.rows) => rows.reduce((sum, row) => sum + Number(row[3]), 0);
    expect(total(ahead.rows)).toBe(total(utc.rows));
    // Fourteen hours ahead of UTC, every prompt after 10:00 UTC falls on the next day.
    expect(ahead.rows.map((row) => row[0])).not.toEqual(utc.rows.map((row) => row[0]));
  });

  it("rejects invalid calendar dates, reversed periods and unknown agents", () => {
    expect(() => usageQuery("usage", { ...filters, since: "2026-02-31" }, "UTC")).toThrow(
      "valid date",
    );
    expect(() => usageQuery("usage", { ...filters, since: "2026-03-30" }, "UTC")).toThrow(
      "first day",
    );
    expect(() => usageQuery("usage", { ...filters, agent: "unrecognized" }, "UTC")).toThrow(
      "agent",
    );
    expect(usageQuery("usage", all, "UTC").selection).toEqual({});
  });

  it("uses server-owned measures and preserves chart output names and evidence eligibility", () => {
    expect(usageQuery("usage", all, "UTC").measures).toEqual([{ name: "prompts" }]);
    expect(usageQuery("usage", all, "UTC").group_by).toEqual([
      { kind: "time", field: "created_at", bucket: "day", timezone: "UTC", alias: "day" },
      "agent",
      "machine",
    ]);
    expect(usageQuery("models", all, "UTC")).toMatchObject({
      measures: [{ name: "model_messages", alias: "messages" }],
      group_by: ["model", "agent", "missing_model"],
      select: ["model", "agent", "messages", "missing_model"],
    });
    expect(usageQuery("responses", all, "UTC").measures).toEqual([
      { name: "responses" },
      { name: "response_characters_mean", alias: "mean_characters" },
    ]);
    expect(usageQuery("turns", all, "UTC").measures).toEqual([
      { name: "turns" },
      { name: "timed_turns" },
      { name: "turn_duration_mean_seconds", alias: "mean_seconds" },
      { name: "turn_duration_p95_seconds", alias: "p95_seconds" },
    ]);
    expect(usageQuery("tools", all, "UTC").measures).toEqual([
      { name: "tool_calls", alias: "calls" },
      { name: "measured_tool_calls", alias: "measured_calls" },
      { name: "tool_duration_mean_ms", alias: "mean_ms" },
      { name: "tool_duration_p95_ms", alias: "p95_ms" },
    ]);
    expect(usageQuery("tools", all, "UTC").group_by).toEqual(["project", "tool_name"]);
    expect(usageEvidenceQuery("turns", all, "UTC").measures).toEqual([
      { name: "turn_duration_mean_seconds", alias: "mean_seconds" },
    ]);
    expect(usageEvidenceQuery("tools", all, "UTC").measures).toEqual([
      { name: "tool_duration_mean_ms", alias: "mean_ms" },
    ]);
    expect(usageEvidenceQuery("models", all, "UTC").evidence?.measures).toEqual(["messages"]);
  });

  it("splits sessions after a strict thirty-minute gap and includes zero and overflow bins", () => {
    const query = usageQuery("sessions", all, "UTC");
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
    expect(usageEvidenceQuery("sessions", all, "UTC").session).toEqual(query.session);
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
      { request: usageEvidenceQuery("usage", all, "UTC") },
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
      { request: usageQuery("usage", selected, "UTC") },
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
      { request: usageEvidenceQuery("usage", selected, "UTC") },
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
