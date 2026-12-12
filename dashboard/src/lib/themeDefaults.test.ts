import { describe, expect, it } from "vitest";
import { defaultThemeControls, parseThemeControls } from "./themeControls";
import { themeWeek } from "./themePresentation";
import { defaultThemeOptions, startingThemeQualification, supportDays } from "./themeScope";
import { parseThemeOptions } from "./themes";

describe("New dashboard qualification", () => {
  it("starts with explicit support requirements while old requests retain compatibility defaults", () => {
    const fresh = defaultThemeOptions();
    expect(fresh.controls?.qualification).toEqual({
      min_units: 1,
      min_chats: 3,
      min_days: 2,
      min_projects: 1,
      min_weight: 0.2,
    });
    const old = { ...fresh };
    delete old.controls;
    expect(parseThemeOptions(old).controls).toBeUndefined();
    expect(parseThemeControls(undefined).qualification).toEqual({
      min_units: 1,
      min_chats: 1,
      min_days: 0,
      min_projects: 0,
      min_weight: 0,
    });
    expect(parseThemeOptions({ ...old, controls: {} }).controls).toEqual(defaultThemeControls());
  });
  it("uses single-chat defaults for source-qualified turns and caps explicit smaller cohorts", () => {
    const a = { source_id: "a", chat_id: "same" };
    const b = { source_id: "b", chat_id: "same" };
    expect(
      startingThemeQualification(
        {
          turns: [
            { ...a, turn_id: "1" },
            { ...a, turn_id: "2" },
          ],
        },
        "UTC",
      ),
    ).toEqual({ min_units: 1, min_chats: 1, min_days: 0, min_projects: 0, min_weight: 0.2 });
    expect(startingThemeQualification({ chats: [a, b] }, "UTC")).toEqual({
      min_units: 1,
      min_chats: 2,
      min_days: 2,
      min_projects: 1,
      min_weight: 0.2,
    });
    expect(
      startingThemeQualification(
        { start: "2026-12-01T00:00:00Z", end: "2026-12-02T00:00:00Z" },
        "UTC",
      ).min_days,
    ).toBe(1);
    expect(startingThemeQualification({}, "UTC")).toEqual(
      defaultThemeOptions().controls?.qualification,
    );
    expect(
      startingThemeQualification(
        { start: "2026-12-01T23:00:00Z", end: "2026-12-02T01:00:00Z" },
        "UTC",
      ).min_days,
    ).toBe(2);
    expect(
      startingThemeQualification(
        { start: "2026-12-01T23:00:00Z", end: "2026-12-02T00:00:00Z" },
        "UTC",
      ).min_days,
    ).toBe(1);
  });
  it("counts the selection's days in its time zone, a daylight-saving day as one", () => {
    // 23:00 to 01:00 UTC is one evening in New York, two days in UTC.
    const evening = { start: "2026-12-01T23:00:00Z", end: "2026-12-02T01:00:00Z" };
    expect(startingThemeQualification(evening, "America/New_York").min_days).toBe(1);
    // The 25-hour 1 November alone, from midnight to midnight in New York.
    const long = { start: "2026-11-01T04:00:00Z", end: "2026-11-02T05:00:00Z" };
    expect(startingThemeQualification(long, "America/New_York").min_days).toBe(1);
    expect(startingThemeQualification(long, "UTC").min_days).toBe(2);
    // Half past midnight in India is still the evening before in UTC.
    const india = { start: "2026-12-01T18:30:00Z", end: "2026-12-02T18:30:00Z" };
    expect(startingThemeQualification(india, "Asia/Kolkata").min_days).toBe(1);
  });
  it("names the home zone in its request, and none for UTC", () => {
    const local = defaultThemeOptions("topics", "America/New_York");
    expect(local.time_zone).toBe("America/New_York");
    expect(defaultThemeOptions()).not.toHaveProperty("time_zone");
    expect(supportDays(local)).toBe("days in America/New_York time");
    expect(supportDays(defaultThemeOptions())).toBe("UTC days");
  });
  it("puts a theme's weeks on the Monday of the zone's week", () => {
    // Sunday 1 November, 22:00 in New York, is Monday 2 November in UTC.
    const evening = Date.parse("2026-11-02T03:00:00Z");
    expect(themeWeek(evening, "America/New_York")).toBe("2026-10-26");
    expect(themeWeek(evening, "UTC")).toBe("2026-11-02");
    // Monday 00:30 in India is still Sunday in UTC.
    expect(themeWeek(Date.parse("2026-11-01T19:00:00Z"), "Asia/Kolkata")).toBe("2026-11-02");
  });
});
