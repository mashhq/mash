import type { InsightFilters } from "./insightQueries";
import { addDays, dayOf } from "./zoneDays";

/** The last `days` days in the home time zone, today included. */
export function usagePeriod(
  days: number,
  timeZone: string,
  now = Date.now(),
): Pick<InsightFilters, "since" | "until"> {
  const today = dayOf(now, timeZone);
  return { since: addDays(today, 1 - days), until: today };
}

export function defaultUsageFilters(timeZone: string): InsightFilters {
  return { ...usagePeriod(30, timeZone), project: "", agent: "", machine: "" };
}

/**
 * The days a chart's brush spans, kept within the displayed period. The
 * chart's days are the home zone's, as the service bucketed them, so a brush
 * names days and no instant is converted here.
 */
export function brushedDays(
  range: readonly [string, string],
  filters: InsightFilters,
): Pick<InsightFilters, "since" | "until"> | null {
  const day = /^\d{4}-\d{2}-\d{2}$/;
  if (!range.every((label) => day.test(label)) || range[0] > range[1]) return null;
  // Day labels order as text: the later start and the earlier end.
  const since = [range[0], filters.since].sort()[1] ?? range[0];
  const until = [range[1], filters.until].sort()[0] ?? range[1];
  return since <= until ? { since, until } : null;
}

export function validUsageDates(filters: InsightFilters): boolean {
  const dates = [filters.since, filters.until];
  return (
    dates.every(
      (date) =>
        /^\d{4}-\d{2}-\d{2}$/.test(date) &&
        Number.isFinite(Date.parse(date)) &&
        new Date(date).toISOString().slice(0, 10) === date,
    ) && filters.since <= filters.until
  );
}
