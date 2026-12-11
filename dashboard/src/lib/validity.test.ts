import { describe, expect, it } from "vitest";
import { dayLabel, monthEnds, spanLabel } from "./validity";

const at = (text: string) => Date.parse(text);
const now = at("2026-12-11T12:00:00Z");

describe("spanLabel", () => {
  it("says since when a statement still holds", () => {
    expect(spanLabel(at("2026-03-04T10:00:00Z"), null, now, "UTC")).toBe("Since Mar 4");
    expect(spanLabel(at("2025-03-04T10:00:00Z"), null, now, "UTC")).toBe("Since Mar 4, 2025");
  });
  it("gives both ends once it was replaced or withdrawn", () => {
    const from = at("2026-03-04T10:00:00Z");
    expect(spanLabel(from, at("2026-11-18T09:00:00Z"), now, "UTC")).toBe("Mar 4 to Nov 18, 2026");
    expect(spanLabel(at("2025-12-30T00:00:00Z"), at("2026-01-02T00:00:00Z"), now, "UTC")).toBe(
      "Dec 30, 2025 to Jan 2, 2026",
    );
  });
  it("covers a start still to come and an unknown start", () => {
    expect(spanLabel(at("2026-12-24T00:00:00Z"), null, now, "UTC")).toBe("From Dec 24");
    expect(spanLabel(null, at("2026-11-18T09:00:00Z"), now, "UTC")).toBe("Until Nov 18, 2026");
    expect(spanLabel(null, null, now, "UTC")).toBeNull();
  });
  it("names the day in the home time zone", () => {
    // 03:00 UTC on March 4 is still March 3 in Los Angeles.
    const from = at("2026-03-04T03:00:00Z");
    expect(spanLabel(from, null, now, "America/Los_Angeles")).toBe("Since Mar 3");
    expect(spanLabel(from, null, now, "Asia/Tokyo")).toBe("Since Mar 4");
  });
});

describe("monthEnds", () => {
  it("ends each earlier month at its last millisecond", () => {
    expect(monthEnds(now, 3, "UTC")).toEqual([
      at("2026-12-01T00:00:00Z") - 1,
      at("2026-11-01T00:00:00Z") - 1,
      at("2026-10-01T00:00:00Z") - 1,
    ]);
    expect(monthEnds(now, 3, "UTC").map((end) => dayLabel(end, "UTC"))).toEqual([
      "Nov 30, 2026",
      "Oct 31, 2026",
      "Sep 30, 2026",
    ]);
  });
  it("follows the home time zone across its clock changes", () => {
    // Los Angeles is at UTC-8 on December 1 and November 1 falls before the
    // clocks go back, at UTC-7.
    expect(monthEnds(now, 2, "America/Los_Angeles")).toEqual([
      at("2026-12-01T08:00:00Z") - 1,
      at("2026-11-01T07:00:00Z") - 1,
    ]);
    expect(monthEnds(at("2027-01-01T02:00:00Z"), 1, "America/Los_Angeles")).toEqual([
      at("2026-12-01T08:00:00Z") - 1,
    ]);
  });
});
