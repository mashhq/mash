// Convert canonical reflection facts to values the month view displays.
import type { ReflectionContext, Share } from "./reflection";

export interface Facts {
  readonly busiestWeekday: string | null;
  readonly peakHour: number | null;
  readonly daysActive: number;
  readonly daysInPeriod: number;
  readonly prompts: number;
  readonly repositories: readonly Share[];
  readonly agents: readonly Share[];
  readonly machines: readonly Share[];
}

export function contextFacts(context: ReflectionContext): Facts {
  const { numbers } = context;
  return {
    busiestWeekday: numbers.busiest_weekday ?? null,
    peakHour: numbers.peak_hour ?? null,
    daysActive: numbers.days_active,
    daysInPeriod: numbers.days_in_period,
    prompts: numbers.prompts,
    repositories: context.repositories.map(({ name, share }) => ({ name, share })),
    agents: context.agents.map(({ agent, share }) => ({ name: agent, share })),
    machines: context.machines.map(({ node, share }) => ({ name: node, share })),
  };
}

/** A list of shares as the page shows it: the largest first, at most this many rows. */
const SHOWN_SHARES = 6;

/** A share row, or the rest of the list folded into one. */
export interface ShownShare extends Share {
  /** How many names an "Other" row folds; 0 for a named row. */
  readonly folded: number;
}

/**
 * The largest shares, and the rest folded into one "Other" row with their
 * summed share, so a month in twelve repositories reads as seven rows. A list
 * one longer than the limit is shown whole: folding one row hides a name for
 * nothing.
 */
export function topShares(items: readonly Share[], limit = SHOWN_SHARES): ShownShare[] {
  const sorted = [...items].sort((a, b) => b.share - a.share || a.name.localeCompare(b.name));
  if (sorted.length <= limit + 1) return sorted.map((item) => ({ ...item, folded: 0 }));
  const rest = sorted.slice(limit);
  return [
    ...sorted.slice(0, limit).map((item) => ({ ...item, folded: 0 })),
    { name: "Other", share: rest.reduce((sum, item) => sum + item.share, 0), folded: rest.length },
  ];
}

/** "Tuesday" for "tuesday". */
export function weekdayLabel(day: string): string {
  return day.charAt(0).toUpperCase() + day.slice(1);
}

/** "4 PM" for 16. */
export function hourLabel(hour: number): string {
  const twelve = hour % 12 || 12;
  return `${twelve} ${hour < 12 ? "AM" : "PM"}`;
}

/** "52%", never "0%" for a share that is there. */
export function percent(share: number): string {
  const value = Math.round(share * 100);
  return share > 0 && value === 0 ? "<1%" : `${value}%`;
}
