import type { InsightFilters } from "./insightQueries";

const DAY = 86_400_000;

export function usagePeriod(
  days: number,
  now = new Date(),
): Pick<InsightFilters, "since" | "until"> {
  const end = Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate());
  return {
    since: new Date(end - (days - 1) * DAY).toISOString().slice(0, 10),
    until: new Date(end).toISOString().slice(0, 10),
  };
}

export function defaultUsageFilters(): InsightFilters {
  return { ...usagePeriod(30), project: "", agent: "", machine: "" };
}

/** A chart selection selects whole UTC days within the displayed period. */
/** The days a chart's brush spans, from the start of the first into the last. */
export function dayRange(range: readonly [string, string]): readonly [number, number] | null {
  const [from, through] = range.map((day) => Date.parse(`${day}T00:00:00Z`));
  return from !== undefined && through !== undefined && from <= through
    ? [from, through + 1]
    : null;
}

export function brushedDays(
  range: readonly [number, number],
  filters: InsightFilters,
): Pick<InsightFilters, "since" | "until"> | null {
  if (!range.every(Number.isFinite) || range[0] >= range[1]) return null;
  const from = Math.max(Date.parse(filters.since), Math.floor(range[0] / DAY) * DAY);
  const through = Math.min(Date.parse(filters.until), Math.floor(range[1] / DAY) * DAY);
  if (!Number.isFinite(from) || !Number.isFinite(through) || from > through) return null;
  return {
    since: new Date(from).toISOString().slice(0, 10),
    until: new Date(through).toISOString().slice(0, 10),
  };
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
