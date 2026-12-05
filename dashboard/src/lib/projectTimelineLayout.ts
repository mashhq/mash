import type { ProjectPhase } from "./projectTimeline";

interface TimelineBand {
  readonly phases: ProjectPhase[];
  readonly start: number;
  end: number;
}

interface TimelineLane {
  readonly topic: ProjectPhase;
  readonly bands: TimelineBand[];
}

/** Preserve exact dates and identities while bounding the interactive overview. */
export function timelineLanes(
  phases: readonly ProjectPhase[],
  start: number,
  end: number,
  pixels: number,
): readonly TimelineLane[] {
  const lanes = new Map<string, TimelineLane>();
  for (const phase of phases) {
    if (!lanes.has(phase.topic_id)) lanes.set(phase.topic_id, { topic: phase, bands: [] });
  }
  const minimumGap = ((end - start) * 3) / Math.max(1, pixels);
  const ordered = phases
    .map((phase) => ({ phase, start: Date.parse(phase.start), end: Date.parse(phase.end) }))
    .filter((phase) => phase.end > start && phase.start < end)
    .sort((a, b) => a.start - b.start || a.end - b.end);
  for (const entry of ordered) {
    const lane = lanes.get(entry.phase.topic_id);
    if (!lane) continue;
    const previous = lane.bands.at(-1);
    if (previous && entry.start - previous.end < minimumGap) {
      // The list remains complete so zoom and the chronological view retain every phase.
      previous.phases.push(entry.phase);
      previous.end = Math.max(previous.end, entry.end);
    } else {
      lane.bands.push({ phases: [entry.phase], start: entry.start, end: entry.end });
    }
  }
  const maximumBands = Math.max(1, Math.floor(300 / lanes.size));
  return [...lanes.values()].map((lane) => ({
    topic: lane.topic,
    bands: limitBands(lane.bands, maximumBands),
  }));
}

function limitBands(bands: TimelineBand[], maximum: number): TimelineBand[] {
  if (bands.length <= maximum) return bands;
  const size = Math.ceil(bands.length / maximum);
  const grouped: TimelineBand[] = [];
  for (let index = 0; index < bands.length; index += size) {
    const members = bands.slice(index, index + size);
    const first = members[0];
    const last = members.at(-1);
    if (first && last)
      grouped.push({
        start: first.start,
        end: last.end,
        phases: members.flatMap((band) => band.phases),
      });
  }
  return grouped;
}

export function timelinePosition(
  first: number,
  last: number,
  start: number,
  end: number,
): { left: number; width: number } {
  const left = Math.max(start, first);
  const right = Math.min(end, last);
  const duration = Math.max(1, end - start);
  return {
    left: ((left - start) / duration) * 100,
    width: (Math.max(0, right - left) / duration) * 100,
  };
}
