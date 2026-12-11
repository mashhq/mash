import { describe, expect, it } from "vitest";
import { brushedDays, dayRange, usagePeriod, validUsageDates } from "./usageState";

const filters = { since: "2026-11-01", until: "2026-11-30", project: "", machine: "", agent: "" };

describe("linked chart periods", () => {
  it("includes today in a thirty-day UTC window", () => {
    expect(usagePeriod(30, new Date("2026-12-01T00:01:00Z"))).toEqual({
      since: "2026-11-02",
      until: "2026-12-01",
    });
  });
  it("clamps and snaps selections to complete displayed UTC days", () => {
    expect(
      brushedDays([Date.parse("2026-10-28T15:00Z"), Date.parse("2026-11-08T12:00Z")], filters),
    ).toEqual({ since: "2026-11-01", until: "2026-11-08" });
    expect(brushedDays([1, 0], filters)).toBeNull();
    expect(brushedDays([NaN, Infinity], filters)).toBeNull();
  });
  it("rejects invalid and reversed calendar dates", () => {
    expect(validUsageDates(filters)).toBe(true);
    expect(validUsageDates({ ...filters, since: "2026-02-30" })).toBe(false);
    expect(validUsageDates({ ...filters, since: "2026-12-01" })).toBe(false);
    expect(validUsageDates({ ...filters, since: "" })).toBe(false);
  });
  it("turns the days a brush spans into a range brushedDays snaps to those days", () => {
    const range = dayRange(["2026-11-03", "2026-11-05"]);
    expect(range && brushedDays(range, filters)).toEqual({
      since: "2026-11-03",
      until: "2026-11-05",
    });
    expect(dayRange(["2026-11-05", "2026-11-03"])).toBeNull();
    expect(dayRange(["not a day", "2026-11-03"])).toBeNull();
  });
});
