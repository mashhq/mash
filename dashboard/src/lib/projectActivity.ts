// A project's activity: its chats by the week they were last active, in the
// home time zone, so every device draws the same weeks.

import type { ChatSummary } from "./types";

const DAY = 86_400_000;

/** The Monday of the week `ms` falls in, in `zone`, as a UTC midnight. */
function weekOf(ms: number, zone: string | undefined): number {
  const day = new Intl.DateTimeFormat("en-CA", {
    timeZone: zone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).format(ms);
  const midnight = Date.parse(`${day}T00:00:00Z`);
  const weekday = new Date(midnight).getUTCDay();
  return midnight - ((weekday + 6) % 7) * DAY;
}

export interface Week {
  /** The week's Monday, such as "Dec 7". */
  readonly label: string;
  readonly chats: number;
}

/** The last `count` weeks up to the one `now` is in, oldest first. */
export function weeklyActivity(
  chats: readonly Pick<ChatSummary, "updatedMs">[],
  now: number,
  zone: string | undefined,
  count = 12,
): Week[] {
  const last = weekOf(now, zone);
  const counts = new Map<number, number>();
  for (const chat of chats) {
    if (chat.updatedMs === undefined) continue;
    const week = weekOf(chat.updatedMs, zone);
    counts.set(week, (counts.get(week) ?? 0) + 1);
  }
  return Array.from({ length: count }, (_, index) => {
    const week = last - (count - 1 - index) * 7 * DAY;
    return {
      label: new Date(week).toLocaleDateString("en", {
        month: "short",
        day: "numeric",
        timeZone: "UTC",
      }),
      chats: counts.get(week) ?? 0,
    };
  });
}
