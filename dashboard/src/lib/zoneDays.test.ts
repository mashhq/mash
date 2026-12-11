import { describe, expect, it } from "vitest";
import { addDays, dayOf, dayStart, zoneName } from "./zoneDays";

const HOUR = 3_600_000;
const newYork = "America/New_York";

describe("days in a time zone", () => {
  it("starts a day at the zone's midnight", () => {
    expect(new Date(dayStart("2026-11-10", "UTC")).toISOString()).toBe("2026-11-10T00:00:00.000Z");
    expect(new Date(dayStart("2026-07-10", newYork)).toISOString()).toBe(
      "2026-07-10T04:00:00.000Z",
    );
    expect(new Date(dayStart("2026-01-10", "Asia/Tokyo")).toISOString()).toBe(
      "2026-01-09T15:00:00.000Z",
    );
  });

  it("keeps the 23-hour day clocks go forward in New York as one day", () => {
    // 8 March 2026: 02:00 EST becomes 03:00 EDT.
    const start = dayStart("2026-03-08", newYork);
    const end = dayStart(addDays("2026-03-08", 1), newYork);
    expect(new Date(start).toISOString()).toBe("2026-03-08T05:00:00.000Z");
    expect(new Date(end).toISOString()).toBe("2026-03-09T04:00:00.000Z");
    expect(end - start).toBe(23 * HOUR);
    expect(dayOf(start, newYork)).toBe("2026-03-08");
    expect(dayOf(end - 1, newYork)).toBe("2026-03-08");
    expect(dayOf(start - 1, newYork)).toBe("2026-03-07");
    expect(dayOf(end, newYork)).toBe("2026-03-09");
  });

  it("keeps the 25-hour day clocks go back in New York as one day", () => {
    // 1 November 2026: 02:00 EDT becomes 01:00 EST.
    const start = dayStart("2026-11-01", newYork);
    const end = dayStart(addDays("2026-11-01", 1), newYork);
    expect(new Date(start).toISOString()).toBe("2026-11-01T04:00:00.000Z");
    expect(new Date(end).toISOString()).toBe("2026-11-02T05:00:00.000Z");
    expect(end - start).toBe(25 * HOUR);
    // Both passes through 01:30 belong to the same day.
    expect(dayOf(Date.parse("2026-11-01T05:30:00Z"), newYork)).toBe("2026-11-01");
    expect(dayOf(Date.parse("2026-11-01T06:30:00Z"), newYork)).toBe("2026-11-01");
    expect(dayOf(end - 1, newYork)).toBe("2026-11-01");
    expect(dayOf(end, newYork)).toBe("2026-11-02");
  });

  it("counts days in zones off the hour", () => {
    // India is five and a half hours ahead, Nepal five and three quarters.
    const start = dayStart("2026-11-10", "Asia/Kolkata");
    expect(new Date(start).toISOString()).toBe("2026-11-09T18:30:00.000Z");
    expect(dayOf(start - 1, "Asia/Kolkata")).toBe("2026-11-09");
    expect(dayOf(start, "Asia/Kolkata")).toBe("2026-11-10");
    expect(dayStart("2026-11-11", "Asia/Kolkata") - start).toBe(24 * HOUR);
    expect(new Date(dayStart("2026-11-10", "Asia/Kathmandu")).toISOString()).toBe(
      "2026-11-09T18:15:00.000Z",
    );
    // Adelaide is half an hour off and changes its clocks: 4 October 2026 has 23 hours.
    expect(
      dayStart("2026-10-05", "Australia/Adelaide") - dayStart("2026-10-04", "Australia/Adelaide"),
    ).toBe(23 * HOUR);
    expect(new Date(dayStart("2026-10-05", "Australia/Adelaide")).toISOString()).toBe(
      "2026-10-04T13:30:00.000Z",
    );
  });

  it("adds calendar days across months and years, whatever a day's length", () => {
    expect(addDays("2026-12-31", 1)).toBe("2027-01-01");
    expect(addDays("2026-03-01", -1)).toBe("2026-02-28");
    expect(addDays("2026-11-01", 29)).toBe("2026-11-30");
    expect(() => addDays("2026-02-30", 1)).toThrow("calendar day");
  });

  it("refuses labels that are not calendar days", () => {
    expect(dayStart("2026-02-30", "UTC")).toBeNaN();
    expect(dayStart("2026-2-3", "UTC")).toBeNaN();
    expect(dayStart("", newYork)).toBeNaN();
  });

  it("names UTC plainly and any other zone as a time", () => {
    expect(zoneName("UTC")).toBe("UTC");
    expect(zoneName(newYork)).toBe("America/New_York time");
  });
});
