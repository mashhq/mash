// The periods a reflection covers: calendar months in the home time zone the
// machine's configuration names (`[analytics] time_zone`, else the machine's
// own zone), from midnight on the first to midnight on the first of the next,
// so a month is the same month on every device that reads it. The default is
// the last complete month; this month so far is offered too.

import { zoneMidnight, zoneOffset } from "./zoneDays";

export interface Period {
  /** RFC 3339, inclusive. */
  readonly start: string;
  /** RFC 3339, exclusive. */
  readonly end: string;
  /** IANA time zone the month's days are counted in. */
  readonly timeZone: string;
  /** "November 2026", or "December 2026 so far". */
  readonly label: string;
  /** The month's own name, for headings: "November". */
  readonly short: string;
}

/** The year and month (0-11) an instant falls in, in a time zone. */
function monthOf(instant: number, timeZone: string): { year: number; month: number } {
  const local = new Date(instant + zoneOffset(instant, timeZone));
  return { year: local.getUTCFullYear(), month: local.getUTCMonth() };
}

function monthName(year: number, month: number): string {
  return new Date(Date.UTC(year, month, 1)).toLocaleString("en-US", {
    month: "long",
    timeZone: "UTC",
  });
}

function period(rawYear: number, rawMonth: number, timeZone: string, soFar: boolean): Period {
  const first = new Date(Date.UTC(rawYear, rawMonth, 1));
  const year = first.getUTCFullYear();
  const month = first.getUTCMonth();
  const name = monthName(year, month);
  return {
    start: new Date(zoneMidnight(year, month, 1, timeZone)).toISOString(),
    end: new Date(zoneMidnight(year, month + 1, 1, timeZone)).toISOString(),
    timeZone,
    label: `${name} ${year}${soFar ? " so far" : ""}`,
    short: soFar ? `${name} so far` : name,
  };
}

/**
 * The months to choose from, newest first: this month so far, then the last
 * complete month (the default) and the four before it.
 */
export function periodChoices(now: number, timeZone: string): readonly Period[] {
  const { year, month } = monthOf(now, timeZone);
  return Array.from({ length: 6 }, (_, back) => period(year, month - back, timeZone, back === 0));
}

/** The period a reflection opens on: the last complete month. */
export function defaultPeriod(choices: readonly Period[]): Period {
  const last = choices[1] ?? choices[0];
  if (!last) throw new Error("No reflection period to choose.");
  return last;
}
