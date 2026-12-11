import { describe, expect, it } from "vitest";
import { brushedDays, usagePeriod, validUsageDates } from "./usageState";

const filters = { since: "2026-11-01", until: "2026-11-30", project: "", machine: "", agent: "" };

describe("linked chart periods", () => {
  it("includes today in a thirty-day window", () => {
    expect(usagePeriod(30, "UTC", Date.parse("2026-12-01T00:01:00Z"))).toEqual({
      since: "2026-11-02",
      until: "2026-12-01",
    });
  });
  it("ends the window on today in the home time zone, not UTC's", () => {
    // 00:01 UTC on 1 December is still the evening of 30 November in New York
    // and already mid-morning in Kolkata.
    const now = Date.parse("2026-12-01T00:01:00Z");
    expect(usagePeriod(7, "America/New_York", now)).toEqual({
      since: "2026-11-24",
      until: "2026-11-30",
    });
    expect(usagePeriod(7, "Asia/Kolkata", now)).toEqual({
      since: "2026-11-25",
      until: "2026-12-01",
    });
    // 19:00 UTC is half past midnight the next day in Kolkata.
    expect(usagePeriod(1, "Asia/Kolkata", Date.parse("2026-12-01T19:00:00Z"))).toEqual({
      since: "2026-12-02",
      until: "2026-12-02",
    });
  });
  it("counts whole days across a daylight-saving change", () => {
    // The week ending 3 November 2026 in New York holds the 25-hour 1 November.
    expect(usagePeriod(7, "America/New_York", Date.parse("2026-11-03T12:00:00Z"))).toEqual({
      since: "2026-10-28",
      until: "2026-11-03",
    });
    expect(usagePeriod(7, "America/New_York", Date.parse("2026-03-10T12:00:00Z"))).toEqual({
      since: "2026-03-04",
      until: "2026-03-10",
    });
  });
  it("keeps a brush to the days it names, within the displayed period", () => {
    expect(brushedDays(["2026-10-28", "2026-11-08"], filters)).toEqual({
      since: "2026-11-01",
      until: "2026-11-08",
    });
    expect(brushedDays(["2026-11-03", "2026-11-05"], filters)).toEqual({
      since: "2026-11-03",
      until: "2026-11-05",
    });
    // A brush across the 25-hour day is still the days it names.
    expect(brushedDays(["2026-11-01", "2026-11-01"], filters)).toEqual({
      since: "2026-11-01",
      until: "2026-11-01",
    });
    expect(brushedDays(["2026-11-05", "2026-11-03"], filters)).toBeNull();
    expect(brushedDays(["not a day", "2026-11-03"], filters)).toBeNull();
    expect(brushedDays(["2026-12-02", "2026-12-04"], filters)).toBeNull();
  });
  it("rejects invalid and reversed calendar dates", () => {
    expect(validUsageDates(filters)).toBe(true);
    expect(validUsageDates({ ...filters, since: "2026-02-30" })).toBe(false);
    expect(validUsageDates({ ...filters, since: "2026-12-01" })).toBe(false);
    expect(validUsageDates({ ...filters, since: "" })).toBe(false);
  });
});
