// When a memory held: the span its pages show, and the days the memory list
// can look back to. Dates are read in the home time zone, so every device
// names the same day.
import { dayOf, zoneMidnight } from "./zoneDays";

function day(ms: number, zone: string | undefined, year: boolean): string {
  return new Date(ms).toLocaleDateString(undefined, {
    timeZone: zone,
    month: "short",
    day: "numeric",
    ...(year ? { year: "numeric" } : {}),
  });
}

/** The home time zone, or the browser's when the dashboard cannot name it. */
function zoneOr(zone: string | undefined): string {
  return zone ?? Intl.DateTimeFormat().resolvedOptions().timeZone;
}

/** A date with its year, such as "Oct 31, 2026". */
export function dayLabel(ms: number, zone?: string): string {
  return day(ms, zone, true);
}

/**
 * When a statement held: "Since Mar 4" while it does, "Mar 4 to Nov 18, 2026"
 * once it was replaced or withdrawn, and "From Mar 4" before it starts. A
 * year is left out only where it is this year's. Null when neither end is
 * known.
 */
export function spanLabel(
  from: number | null,
  until: number | null,
  now: number,
  zone?: string,
): string | null {
  const year = (ms: number) => dayOf(ms, zoneOr(zone)).slice(0, 4);
  if (until === null) {
    if (from === null) return null;
    return `${from > now ? "From" : "Since"} ${day(from, zone, year(from) !== year(now))}`;
  }
  if (from === null) return `Until ${day(until, zone, true)}`;
  return `${day(from, zone, year(from) !== year(until))} to ${day(until, zone, true)}`;
}

/**
 * The last moment of each of the `count` months before this one, newest
 * first: the days "as it stood on" offers.
 */
export function monthEnds(now: number, count: number, zone?: string): number[] {
  const home = zoneOr(zone);
  const [year = 1970, month = 1] = dayOf(now, home).split("-").map(Number);
  // The first of a month begins a millisecond after the month before ends.
  return Array.from(
    { length: count },
    (_, back) => zoneMidnight(year, month - 1 - back, 1, home) - 1,
  );
}
