import { describe, expect, it } from "vitest";
import { previousPeriodParameters } from "./insightReports";

describe("previous report periods", () => {
  it("keeps local midnight across the spring daylight-saving transition", () => {
    expect(
      previousPeriodParameters(
        { from: "2026-03-30T00:00:00+02:00", to: "2026-03-31T00:00:00+02:00", agent: "codex" },
        { mode: "rolling", days: 1 },
        "Europe/Berlin",
      ),
    ).toEqual({ from: "2026-03-28T23:00:00.000Z", to: "2026-03-29T22:00:00.000Z", agent: "codex" });
  });
  it("uses the fixed date count across the autumn daylight-saving transition", () => {
    expect(
      previousPeriodParameters(
        { from: "2026-10-26T00:00:00+01:00", to: "2026-10-28T00:00:00+01:00" },
        { mode: "fixed", start: "2026-10-26", end: "2026-10-28" },
        "Europe/Berlin",
      ),
    ).toEqual({ from: "2026-10-23T22:00:00.000Z", to: "2026-10-25T23:00:00.000Z" });
  });
  it("uses an equal duration when the query supplies raw bounds", () => {
    expect(
      previousPeriodParameters(
        { from: "2026-03-29T12:00:00Z", to: "2026-03-29T18:00:00Z" },
        null,
        "UTC",
      ),
    ).toEqual({ from: "2026-03-29T06:00:00.000Z", to: "2026-03-29T12:00:00.000Z" });
  });
  it("rejects missing and reversed bounds", () => {
    expect(() => previousPeriodParameters({}, null, "UTC")).toThrow("valid $from");
    expect(() =>
      previousPeriodParameters({ from: "2026-12-03", to: "2026-12-02" }, null, "UTC"),
    ).toThrow("valid $from");
  });
});
