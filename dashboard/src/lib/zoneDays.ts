// Calendar days in a named time zone: the one date arithmetic Insights uses
// for Your month's periods, Usage's days and the Themes scope. Days are
// "YYYY-MM-DD" labels; only their two ends are instants, so a day that lasts
// 23 or 25 hours across a daylight-saving change is still one day.

/** How far ahead of UTC the zone's clock is at an instant, in milliseconds. */
export function zoneOffset(instant: number, timeZone: string): number {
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

/** The instant a calendar day (month 0-11, day from 1, either may overflow) begins in a zone. */
export function zoneMidnight(year: number, month: number, day: number, timeZone: string): number {
  const guess = Date.UTC(year, month, day);
  const first = guess - zoneOffset(guess, timeZone);
  // Across a daylight-saving change the offset at the answer can differ.
  return guess - zoneOffset(first, timeZone);
}

function parts(day: string): readonly [number, number, number] | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day);
  if (!match) return null;
  const [year, month, date] = [Number(match[1]), Number(match[2]), Number(match[3])];
  return new Date(Date.UTC(year, month - 1, date)).toISOString().slice(0, 10) === day
    ? [year, month, date]
    : null;
}

/** The instant a day begins in a zone; NaN when the label is not a calendar day. */
export function dayStart(day: string, timeZone: string): number {
  const date = parts(day);
  return date ? zoneMidnight(date[0], date[1] - 1, date[2], timeZone) : Number.NaN;
}

/** The day an instant falls on in a zone. */
export function dayOf(instant: number, timeZone: string): string {
  return new Date(instant + zoneOffset(instant, timeZone)).toISOString().slice(0, 10);
}

/** The day a number of calendar days after (or before) another. */
export function addDays(day: string, count: number): string {
  const date = parts(day);
  if (!date) throw new Error("Not a calendar day.");
  return new Date(Date.UTC(date[0], date[1] - 1, date[2] + count)).toISOString().slice(0, 10);
}

/** How a label names the zone its dates are in: "UTC", or "America/New_York time". */
export function zoneName(timeZone: string): string {
  return timeZone === "UTC" ? "UTC" : `${timeZone} time`;
}
