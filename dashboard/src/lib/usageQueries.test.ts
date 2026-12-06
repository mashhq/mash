import { describe, expect, it } from "vitest";
import { chats } from "../demo/history";
import { insightDemo } from "../demo/insights";
import { usageFixture } from "../demo/usage";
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
      expect(evidence.sql).toContain("c.source_id, c.id AS chat_id");
      expect(evidence.sql).toContain("c.node AS node_id");
      expect(evidence.sql).toContain(`LIMIT ${usageEvidenceLimit}`);
      expect(query.sql).not.toContain("c.started_at");
      expect(query.sql).not.toContain("m.content");
      expect(query.sql).not.toContain("m.dialogue_text");
    }
  });

  it("rejects invalid calendar dates, reversed periods and unknown agents", () => {
    expect(() => usageQuery("usage", { ...filters, since: "2026-02-31" })).toThrow("valid date");
    expect(() => usageQuery("usage", { ...filters, since: "2026-03-30" })).toThrow("first day");
    expect(() => usageQuery("usage", { ...filters, agent: "unrecognized" })).toThrow("agent");
    expect(usageQuery("usage", all).selection).toEqual({});
  });

  it("keeps units explicit and only uses canonical identity joins", () => {
    expect(usageQuery("usage", all).sql).toContain("m.role = 'user' AND m.has_dialogue");
    expect(usageQuery("models", all).sql).toContain("m.role = 'assistant' AND m.has_dialogue");
    expect(usageQuery("models", all).sql).toContain("GROUP BY 1, 2, 4");
    expect(usageQuery("models", all).sql).not.toContain("requested_model_id");
    expect(usageQuery("responses", all).sql).toContain(
      "avg(m.dialogue_characters)::double precision",
    );
    expect(usageQuery("turns", all).sql).toContain(
      "extract(epoch FROM t.updated_at - t.created_at)",
    );
    expect(usageQuery("tools", all).sql).toContain("t.duration_status = 'measured'");
    expect(usageQuery("tools", all).sql).toContain(
      "GROUP BY c.project, coalesce(t.tool_name, 'Unknown tool')",
    );
    expect(usageEvidenceQuery("tools", all).sql).toContain("WHERE t.duration_status = 'measured'");
    for (const { id } of usageQuestions)
      expect(usageQuery(id, all).sql).toMatch(
        /c\.source_id = [mst]\.source_id AND c\.id = [mst]\.chat_id/,
      );
  });

  it("splits sessions after a strict thirty-minute gap and includes zero and overflow bins", () => {
    const query = usageQuery("sessions", all).sql;
    expect(query).toContain("PARTITION BY source_id, chat_id ORDER BY created_at, ordinal, id");
    expect(query).toContain("created_at - previous_at) > 1800");
    expect(query).toContain("WHEN minutes < 5 THEN 0");
    expect(query).toContain("WHEN minutes < 240 THEN 120 ELSE 240");
    expect(query).toContain("WHEN minutes < 240 THEN 240 ELSE NULL");
    expect(query).toContain("/ 60.0 AS minutes");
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
    const reply = insightDemo("/api/insights/query", usageEvidenceQuery("usage", all), now);
    expect(reply.status).toBe(200);
    const evidence = parseResult(reply.body);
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
    const reply = insightDemo("/api/insights/query", usageQuery("usage", selected), now);
    expect(reply.status).toBe(200);
    const result = parseResult(reply.body);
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
      "/api/insights/query",
      usageEvidenceQuery("usage", selected),
      crossingMidnight,
    );
    const evidence = parseResult(reply.body);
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
