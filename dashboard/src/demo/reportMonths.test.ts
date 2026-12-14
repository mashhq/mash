import { describe, expect, it } from "vitest";
import { object, parseResult } from "../lib/insights";
import { parseThemeResult } from "../lib/themes";
import { transport } from "./backend";
import { insightDemo } from "./insights";
import { monthlyPage } from "./reportMonths";

const now = Date.UTC(2026, 11, 14);
const preset = { month: "2026-11-01", time_zone: "America/New_York" };
const page = monthlyPage(preset, now);
const identity = {
  preset,
  id: page.prepared.report.id,
  expected_revision: page.prepared.report.revision,
  expected_scope_key: page.prepared.scope_key,
  expected_source_revision: page.data.context.source_revision,
};
const call = (path: string, body: unknown) =>
  insightDemo(`/api/insights/documents/${path}`, body, now);

describe("fictional monthly reports through the common API", () => {
  it("returns the report's local calendar period and independently written sections", async () => {
    expect(page.prepared.period).toEqual({
      start: "2026-11-01T04:00:00.000Z",
      end: "2026-12-01T05:00:00.000Z",
      time_zone: preset.time_zone,
    });
    expect(page.data.sections.filter((section) => section.result)).toHaveLength(9);
    const response = await transport("/api/insights/documents/month", {
      method: "POST",
      body: JSON.stringify(preset),
    });
    expect(response.status).toBe(200);
    expect(object(await response.json()).prepared).toEqual(page.prepared);
    expect(call("month/writing", preset).body).toEqual({ state: "idle" });
    expect(call("writing", { ...identity, section_id: "summary" }).body).toEqual({ state: "idle" });
  });

  it("draws the chart and its hourly drilldown, and refuses stale evidence or invalid hours", () => {
    const chart = { ...identity, section_id: "activity" };
    const result = parseResult(call("chart", chart).body);
    expect(result.rows.length).toBeGreaterThan(0);
    expect(result.provenance.source_revision).toBe(page.data.context.source_revision);
    const hour = parseResult(call("chart", { ...chart, hour: { weekday: 2, hour: 16 } }).body);
    expect(hour.columns.map((column) => column.name)).toContain("chat_id");
    expect(hour.rows.length).toBeGreaterThan(0);
    expect(call("chart", { ...chart, expected_source_revision: "stale" }).status).toBe(400);
    expect(call("chart", { ...chart, expected_scope_key: "another" }).status).toBe(400);
    expect(call("chart", { ...chart, hour: { weekday: 8, hour: 24 } }).status).toBe(400);
  });

  it("limits map members to exactly the report's chat references", () => {
    const result = parseThemeResult(call("chart", { ...identity, section_id: "chat_map" }).body);
    const allowed = new Set(page.data.context.chats.map((chat) => JSON.stringify(chat.ref)));
    const members = Object.values(result.memberships).flat();
    expect(members.length).toBe(allowed.size);
    expect(
      members.every((member) =>
        allowed.has(
          JSON.stringify({ source_id: member.ref.source_id, chat_id: member.ref.chat_id }),
        ),
      ),
    ).toBe(true);
  });

  it("never pretends to generate, and validates month and section identities", () => {
    const current = monthlyPage({ month: "2026-12-01", time_zone: "UTC" }, now);
    expect(current.data.sections.every((section) => section.result === null)).toBe(true);
    expect(call("month/generate", preset).status).toBe(400);
    expect(call("generate", { ...identity, section_id: "summary" }).status).toBe(400);
    expect(call("month", { ...preset, month: "2026-11-02" }).status).toBe(400);
    expect(call("month", { ...preset, time_zone: "made-up" }).status).toBe(400);
    expect(
      call("writing", { ...identity, expected_revision: 2, section_id: "summary" }).status,
    ).toBe(400);
    expect(call("writing", { ...identity, section_id: "unknown" }).status).toBe(400);
  });
});
