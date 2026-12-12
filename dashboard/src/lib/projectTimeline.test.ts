import { describe, expect, it } from "vitest";
import { projectTimelineResult } from "../stories/fixtures";
import {
  parseProjectTimeline,
  phaseLabel,
  timelineEvidenceTime,
  timelineRange,
} from "./projectTimeline";
import { defaultThemePresentation } from "./themeControls";
import { dayStart } from "./zoneDays";

const timeline = projectTimelineResult.phases;
const units = projectTimelineResult.timelineUnits ?? [];
const topics = projectTimelineResult.summaries.map((topic) => topic.id);
describe("project timeline evidence", () => {
  it("retains recurring phases and canonical source indices", () => {
    const parsed = parseProjectTimeline(timeline, units.length, topics);
    expect(parsed?.phases.length).toBeGreaterThan(1);
    expect(parsed?.phases[0]?.topic_id).toBe(parsed?.phases.at(-1)?.topic_id);
    for (const phase of parsed?.phases ?? [])
      for (const index of phase.unit_indices) expect(units[index]?.ref.source_id).toBeTruthy();
  });
  it("rejects evidence outside the result's source units", () => {
    expect(() => parseProjectTimeline(timeline, 0, topics)).toThrow("unknown timeline source");
  });
  it("rejects unknown theme references", () => {
    expect(() => parseProjectTimeline(timeline, units.length, [])).toThrow(
      "unknown timeline theme",
    );
  });
  it("rejects reversed ranges and invalid dates", () => {
    const phase = timeline?.phases[0];
    expect(() =>
      parseProjectTimeline(
        { ...timeline, phases: [{ ...phase, start: "2026-02-30" }] },
        units.length,
        topics,
      ),
    ).toThrow("invalid timeline date");
    expect(() =>
      parseProjectTimeline(
        { ...timeline, phases: [{ ...phase, end: phase?.start }] },
        units.length,
        topics,
      ),
    ).toThrow("invalid timeline range");
  });
  it("renames one recurrence without renaming its other phases", () => {
    const phase = timeline?.phases[0];
    const other = timeline?.phases.at(-1);
    if (!phase || !other) throw new Error("Missing recurring fixture");
    const presentation = {
      ...defaultThemePresentation(),
      labels: [{ signature: phase.id, label: "Reliability sprint" }],
    };
    expect(phaseLabel(phase, presentation)).toBe("Reliability sprint");
    expect(phaseLabel(other, presentation)).toBe(other.label);
  });
  it("shows exclusive end dates as inclusive calendar dates", () => {
    expect(timelineRange("2026-11-02", "2026-11-05")).toContain("4");
  });
  it("includes years across year boundaries and when the wider timeline needs them", () => {
    expect(timelineRange("2026-12-30", "2027-01-03")).toContain("2026");
    expect(timelineRange("2026-12-30", "2027-01-03")).toContain("2027");
    expect(timelineRange("2026-12-30", "2027-01-01")).not.toContain("2026");
    expect(timelineRange("2036-12-11", "2036-12-13", true)).toContain("2036");
  });
  it("dates evidence using an observation within the selected recurring phase", () => {
    const phase = timeline?.phases[0];
    if (!phase) throw new Error("Missing phase fixture");
    const start = Date.parse(phase.start);
    const end = Date.parse(phase.end);
    expect(timelineEvidenceTime([start - 86400000, end, start + 1000], phase, null, "UTC")).toBe(
      start,
    );
    expect(timelineEvidenceTime([end], phase, null, "UTC")).toBeNull();
  });
  it("dates evidence on the day its zone observed it", () => {
    const phase = timeline?.phases[0];
    if (!phase) throw new Error("Missing phase fixture");
    // Midnight in India (UTC+05:30) on the phase's first day is the evening
    // before in UTC.
    const midnight = dayStart(phase.start, "Asia/Kolkata");
    expect(timelineEvidenceTime([midnight], phase, null, "Asia/Kolkata")).toBe(
      Date.parse(phase.start),
    );
    expect(timelineEvidenceTime([midnight], phase, null, "UTC")).toBeNull();
  });
  it("dates change evidence using the closest observation in a long turn", () => {
    const marker = timeline?.markers[0];
    if (!marker) throw new Error("Missing change fixture");
    const period = Date.parse(marker.period);
    const old = period - 90 * 86400000;
    const previous = period - 2 * 86400000;
    const current = period + 1000;
    expect(timelineEvidenceTime([old, previous, current], null, marker, "UTC")).toBe(period);
    expect(timelineEvidenceTime([old, previous], null, marker, "UTC")).toBe(previous);
    expect(timelineEvidenceTime([], null, marker, "UTC")).toBeNull();
  });
  it("restores the suggested label after reopening a renamed saved phase", () => {
    const phase = timeline?.phases[0];
    if (!phase) throw new Error("Missing phase fixture");
    expect(phaseLabel({ ...phase, label: "Saved custom name" }, defaultThemePresentation())).toBe(
      phase.topic_label,
    );
  });
});
