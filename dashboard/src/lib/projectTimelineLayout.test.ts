import { describe, expect, it } from "vitest";
import { recurringTimeline } from "../components/ProjectTimeline.fixtures";
import { timelineLanes, timelinePosition } from "./projectTimelineLayout";

const day = 86_400_000;
const start = Date.parse("2026-01-01");
describe("timeline resolution", () => {
  it("keeps exact time positions and gaps without rounding into a shared column", () => {
    const first = timelinePosition(start, start + day, start, start + 399 * day);
    const second = timelinePosition(start + 2 * day, start + 3 * day, start, start + 399 * day);
    expect(first.width).toBeCloseTo(100 / 399);
    expect(second.left - first.left - first.width).toBeCloseTo(first.width);
  });
  it("clips phases to the visible window without inflating their width", () => {
    expect(timelinePosition(start - day, start + day, start, start + 4 * day)).toEqual({
      left: 0,
      width: 25,
    });
    expect(timelinePosition(start + 3 * day, start + 6 * day, start, start + 4 * day)).toEqual({
      left: 75,
      width: 25,
    });
  });
  it("groups unresolved recurrences while retaining all ten thousand identities", () => {
    const result = recurringTimeline(10000);
    const timeline = result.phases;
    if (!timeline?.coverage.end) throw new Error("Missing fixture timeline");
    const lanes = timelineLanes(timeline.phases, start, Date.parse(timeline.coverage.end), 740);
    expect(lanes).toHaveLength(5);
    expect(lanes.map((lane) => lane.bands.length)).toEqual([1, 1, 1, 1, 1]);
    expect(
      new Set(
        lanes.flatMap((lane) => lane.bands.flatMap((band) => band.phases.map((phase) => phase.id))),
      ).size,
    ).toBe(10000);
    expect(lanes[0]?.bands[0]?.phases).toHaveLength(2000);
  });
  it("restores individual gaps on zoom and excludes the exclusive end", () => {
    const phases = recurringTimeline(1000).phases?.phases ?? [];
    const lanes = timelineLanes(phases, start, start + 14 * day, 740);
    expect(lanes.map((lane) => lane.bands.length)).toEqual([7, 7, 7, 7, 7]);
    expect(lanes.every((lane) => lane.bands.every((band) => band.phases.length === 1))).toBe(true);
    expect(
      timelineLanes(phases, start + day, start + 2 * day, 740).every(
        (lane) => lane.bands.length === 0,
      ),
    ).toBe(true);
  });
  it("bounds interactive summaries even when fifty sparse lanes have resolvable gaps", () => {
    const timeline = recurringTimeline(10000, { topicCount: 50 }).phases;
    if (!timeline?.coverage.end) throw new Error("Missing fixture timeline");
    const lanes = timelineLanes(timeline.phases, start, Date.parse(timeline.coverage.end), 740);
    expect(lanes).toHaveLength(50);
    expect(lanes.flatMap((lane) => lane.bands).length).toBeLessThanOrEqual(300);
    expect(lanes.flatMap((lane) => lane.bands.flatMap((band) => band.phases))).toHaveLength(10000);
    expect(lanes.every((lane) => lane.bands.every((band) => band.phases.length > 1))).toBe(true);
  });
  it("keeps sparse phases individually represented when there is room", () => {
    const timeline = recurringTimeline(60, { daysBetween: 30 }).phases;
    if (!timeline?.coverage.end) throw new Error("Missing fixture timeline");
    const lanes = timelineLanes(timeline.phases, start, Date.parse(timeline.coverage.end), 740);
    expect(lanes.flatMap((lane) => lane.bands)).toHaveLength(60);
    expect(lanes.every((lane) => lane.bands.every((band) => band.phases.length === 1))).toBe(true);
  });
});
