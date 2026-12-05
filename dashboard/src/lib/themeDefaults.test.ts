import { describe, expect, it } from "vitest";
import { defaultThemeControls, parseThemeControls } from "./themeControls";
import { defaultThemeOptions, startingThemeQualification } from "./themeScope";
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
      startingThemeQualification({
        turns: [
          { ...a, turn_id: "1" },
          { ...a, turn_id: "2" },
        ],
      }),
    ).toEqual({ min_units: 1, min_chats: 1, min_days: 0, min_projects: 0, min_weight: 0.2 });
    expect(startingThemeQualification({ chats: [a, b] })).toEqual({
      min_units: 1,
      min_chats: 2,
      min_days: 2,
      min_projects: 1,
      min_weight: 0.2,
    });
    expect(
      startingThemeQualification({ start: "2026-12-01T00:00:00Z", end: "2026-12-02T00:00:00Z" })
        .min_days,
    ).toBe(1);
    expect(startingThemeQualification({})).toEqual(defaultThemeOptions().controls?.qualification);
    expect(
      startingThemeQualification({ start: "2026-12-01T23:00:00Z", end: "2026-12-02T01:00:00Z" })
        .min_days,
    ).toBe(2);
    expect(
      startingThemeQualification({ start: "2026-12-01T23:00:00Z", end: "2026-12-02T00:00:00Z" })
        .min_days,
    ).toBe(1);
  });
});
