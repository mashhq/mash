import { describe, expect, it, vi } from "vitest";
import { insightDemo } from "../demo/insights";
import { usageFixture } from "../demo/usage";
import { parseBuilderResult, runBuilder } from "./insightBuilder";
import { send } from "./transport";
import { usageQuery, usageQuestions } from "./usageQueries";

vi.mock("./transport", () => ({ send: vi.fn() }));

const filters = { since: "", until: "", project: "", agent: "", machine: "" };
const now = Date.parse("2026-03-29T12:00:00Z");
const execution = {
  version: 1,
  result: usageFixture("usage", filters, now),
  timing_ms: { queue: 1.5, database: 23, total: 25.25 },
  advice: [{ code: "fixture", message: "Example performance advice." }],
};

describe("analytical builder response boundary", () => {
  it("preserves chart data, coverage, provenance and measured performance", async () => {
    vi.mocked(send).mockResolvedValueOnce(Response.json(execution));
    const request = usageQuery("usage", filters, "UTC");
    const result = await runBuilder(request, new AbortController().signal);
    expect(result).toEqual(execution);
    expect(send).toHaveBeenLastCalledWith(
      "/api/insights/builder/query",
      expect.objectContaining({ method: "POST", body: JSON.stringify({ request }) }),
    );
  });

  it.each([undefined, 0, 2, "1"])("rejects unsupported version %s", (version) => {
    expect(() => parseBuilderResult({ ...execution, version })).toThrow("newer dashboard");
  });

  it.each([null, -1, Infinity, NaN, "1", undefined])("rejects invalid timing %s", (value) => {
    for (const field of ["queue", "database", "total"])
      expect(() =>
        parseBuilderResult({
          ...execution,
          timing_ms: { ...execution.timing_ms, [field]: value },
        }),
      ).toThrow("duration");
  });

  it("validates advice and the nested ordinary query result", () => {
    expect(() => parseBuilderResult({ ...execution, advice: null })).toThrow();
    expect(() =>
      parseBuilderResult({ ...execution, advice: [{ code: "test", message: 4 }] }),
    ).toThrow();
    expect(() =>
      parseBuilderResult({
        ...execution,
        result: { ...execution.result, rows: [["missing columns"]] },
      }),
    ).toThrow("mismatched columns");
  });

  it("propagates cancellation through the builder endpoint", async () => {
    const controller = new AbortController();
    vi.mocked(send).mockImplementationOnce(
      (_path, init) =>
        new Promise((_resolve, reject) => {
          const signal = init.signal;
          if (!signal) throw new Error("Builder requests must carry a cancellation signal.");
          signal.addEventListener("abort", () => reject(signal.reason), { once: true });
        }),
    );
    const pending = runBuilder(usageQuery("sessions", filters, "UTC"), controller.signal);
    controller.abort();
    await expect(pending).rejects.toMatchObject({ name: "AbortError" });
  });

  it("validates the synthetic execution envelope for every built-in view", () => {
    for (const { id } of usageQuestions) {
      const reply = insightDemo(
        "/api/insights/builder/query",
        { request: usageQuery(id, filters, "UTC") },
        now,
      );
      expect(reply.status).toBe(200);
      const result = parseBuilderResult(reply.body);
      expect(result.result).toEqual(usageFixture(id, filters, now));
      expect(result.timing_ms.database).toBe(0);
      expect(result.advice[0]?.message).toContain("fixture preparation");
    }
  });

  it("refuses custom or malformed builder requests in the synthetic demo", () => {
    for (const request of [
      { ...usageQuery("usage", filters, "UTC"), group_by: ["project"] },
      { ...usageQuery("usage", filters, "UTC"), version: 2 },
      { ...usageQuery("usage", filters, "UTC"), sql: "SELECT secret" },
    ]) {
      const reply = insightDemo("/api/insights/builder/query", { request }, now);
      expect(reply.status).toBe(400);
    }
  });
});
