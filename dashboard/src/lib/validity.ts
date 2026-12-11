// When a memory held: the span its pages show, and the days the memory list
// can look back to. Dates are read in the home time zone, so every device
// names the same day.

function day(ms: number, zone: string | undefined, year: boolean): string {
  return new Date(ms).toLocaleDateString(undefined, {
    timeZone: zone,
    month: "short",
    day: "numeric",
    ...(year ? { year: "numeric" } : {}),
  });
}

/** The zone's calendar and clock at `ms`, as the UTC time that reads the same. */
function wall(ms: number, zone: string | undefined): number {
  const parts = new Intl.DateTimeFormat("en-US", {
    timeZone: zone,
    hourCycle: "h23",
    year: "numeric",
    month: "numeric",
    day: "numeric",
    hour: "numeric",
    minute: "numeric",
    second: "numeric",
  }).formatToParts(ms);
  const part = (type: string) => Number(parts.find((entry) => entry.type === type)?.value);
  return Date.UTC(
    part("year"),
    part("month") - 1,
    part("day"),
    part("hour"),
    part("minute"),
    part("second"),
  );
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
  const year = (ms: number) => new Date(wall(ms, zone)).getUTCFullYear();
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
  const local = new Date(wall(now, zone));
  const ends: number[] = [];
  for (let back = 0; back < count; back += 1) {
    // Midnight on the first of the month, as that zone's clock reads it.
    const first = Date.UTC(local.getUTCFullYear(), local.getUTCMonth() - back, 1);
    let at = first - (wall(first, zone) - first);
    // Across a clock change the first guess is an hour out.
    at -= wall(at, zone) - first;
    ends.push(at - 1);
  }
  return ends;
}
