import { describe, expect, it } from "vitest";
import { defaultPeriod, periodChoices, reflectCommand } from "./reflectionPeriod";

describe("periodChoices", () => {
  it("offers this month so far, then finished months, opening on the last complete one", () => {
    const choices = periodChoices(Date.UTC(2026, 11, 9, 12), "UTC");
    expect(choices.map((choice) => choice.label)).toEqual([
      "December 2026 so far",
      "November 2026",
      "October 2026",
      "September 2026",
      "August 2026",
      "July 2026",
    ]);
    const november = defaultPeriod(choices);
    expect(november).toMatchObject({
      start: "2026-11-01T00:00:00.000Z",
      end: "2026-12-01T00:00:00.000Z",
      short: "November",
    });
    expect(reflectCommand(november)).toBe("/mash:reflect November 2026");
  });

  it("counts months from midnight in the reader's zone, across daylight saving", () => {
    const [, october] = periodChoices(Date.UTC(2026, 10, 15), "America/New_York");
    // October begins in daylight time (UTC-4) and ends in standard time (UTC-5).
    expect(october?.start).toBe("2026-10-01T04:00:00.000Z");
    expect(october?.end).toBe("2026-11-01T04:00:00.000Z");
    const [, march] = periodChoices(Date.UTC(2026, 3, 10), "America/New_York");
    expect(march?.start).toBe("2026-03-01T05:00:00.000Z");
    expect(march?.end).toBe("2026-04-01T04:00:00.000Z");
  });

  it("crosses into the previous year", () => {
    const choices = periodChoices(Date.UTC(2027, 0, 3), "Pacific/Auckland");
    expect(choices[1]?.label).toBe("December 2026");
    expect(choices[1]?.start).toBe("2026-11-30T11:00:00.000Z");
  });

  it("uses the zone's own date for the current month", () => {
    // 23:30 UTC on 31 January is already 1 February in Tokyo.
    const [current] = periodChoices(Date.UTC(2027, 0, 31, 23, 30), "Asia/Tokyo");
    expect(current?.label).toBe("February 2027 so far");
  });
});
