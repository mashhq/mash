// The periods a reflection covers: calendar months in the reader's own time
// zone, from midnight on the first to midnight on the first of the next. The
// default is the last complete month; this month so far is offered too.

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

/** The reader's time zone, as the browser reports it. */
export function readerTimeZone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
}

/** How far ahead of UTC the zone's clock is at an instant, in milliseconds. */
function offset(instant: number, timeZone: string): number {
  const parts = Object.fromEntries(
    new Intl.DateTimeFormat("en-US", {
      timeZone,
      hourCycle: "h23",
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
    })
      .formatToParts(instant)
      .map((part) => [part.type, Number(part.value)]),
  );
  const local = Date.UTC(
    parts.year ?? 1970,
    (parts.month ?? 1) - 1,
    parts.day ?? 1,
    parts.hour ?? 0,
    parts.minute ?? 0,
    parts.second ?? 0,
  );
  return local - (instant - (instant % 1000));
}

/** The instant the first of a month begins in a time zone. */
function monthStart(year: number, month: number, timeZone: string): number {
  const guess = Date.UTC(year, month, 1);
  const first = guess - offset(guess, timeZone);
  // Across a daylight-saving change the offset at the answer can differ.
  return guess - offset(first, timeZone);
}

/** The year and month (0-11) an instant falls in, in a time zone. */
function monthOf(instant: number, timeZone: string): { year: number; month: number } {
  const local = new Date(instant + offset(instant, timeZone));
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
    start: new Date(monthStart(year, month, timeZone)).toISOString(),
    end: new Date(monthStart(year, month + 1, timeZone)).toISOString(),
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

/** The plugin command that writes this period's reflection in an agent. */
export function reflectCommand(period: Period): string {
  return `/mash:reflect ${period.label}`;
}
