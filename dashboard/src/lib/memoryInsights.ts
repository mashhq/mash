// What the Insights Memory tab draws, worked out from the rows its four
// queries return (memoryQueries.ts): records saved each week, what agents
// asked for, how long since each record was asked for or confirmed, and the
// recalls that found nothing. Every mark keeps the records behind it, so
// choosing one lists them. Days and weeks are the home time zone's.
import { agentInfo, agentNamed } from "./agents";
import type { ChartPoint } from "./insightChart";
import type { UsageLog } from "./memoryQueries";
import type { MemoryData, Miss, ReadCount, SavedRecord } from "./memoryRows";
import { addDays, dayOf } from "./zoneDays";

const DAY = 86_400_000;
/** The most weeks the first chart shows, and the most series either chart colours. */
const MAX_WEEKS = 52;
const MAX_SERIES = 7;
/** The most records the asked chart draws a bar for. */
const MAX_ASKED = 8;
const OTHER = "Other";

/** An agent's name as the dashboard writes it; a program Mash does not know keeps its own. */
export function agentLabel(agent: string): string {
  const known = agentNamed(agent);
  return known ? agentInfo(known).name : agent;
}

/** A record that still applies: not replaced and not withdrawn. */
const stands = (record: SavedRecord): boolean =>
  record.state !== "superseded" && record.state !== "withdrawn";

/** The Monday of the week a moment falls in, in the zone. */
export function weekOf(instant: number, timeZone: string): string {
  const day = dayOf(instant, timeZone);
  const weekday = new Date(`${day}T00:00:00Z`).getUTCDay();
  return addDays(day, -((weekday + 6) % 7));
}

/** A day label as a chart axis names it: "Sep 7". */
export function dayLabel(day: string): string {
  return new Date(`${day}T00:00:00Z`).toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    timeZone: "UTC",
  });
}

/** A moment as a date in the zone: "Dec 11, 2026". */
export function dateLabel(instant: number, timeZone: string): string {
  return new Date(instant).toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
    timeZone,
  });
}

/** The largest groups by count, largest first; the rest are "Other". */
function leading(names: readonly string[]): readonly string[] {
  const counts = new Map<string, number>();
  for (const name of names) counts.set(name, (counts.get(name) ?? 0) + 1);
  return [...counts]
    .sort((left, right) => right[1] - left[1] || left[0].localeCompare(right[0]))
    .slice(0, MAX_SERIES)
    .map(([name]) => name);
}

export interface SavedChart {
  readonly points: readonly ChartPoint[];
  /** Every week shown, in order, including those nothing was saved in. */
  readonly weeks: readonly string[];
  readonly seriesOrder: readonly string[];
  /** The records saved in each week shown, by week. */
  readonly byWeek: ReadonlyMap<string, readonly SavedRecord[]>;
  readonly total: number;
  /** The day the first record was saved. */
  readonly since: string | null;
  /** Records saved before the first week shown. */
  readonly earlier: number;
}

/** Records by the week they were first saved, coloured by project or by kind. */
export function savedChart(
  records: readonly SavedRecord[],
  by: "project" | "kind",
  timeZone: string,
): SavedChart {
  const group = (record: SavedRecord) => (by === "project" ? record.project : record.kind);
  const named = leading(records.map(group));
  const weekOfRecord = new Map(
    records.map((record) => [record.key, weekOf(record.savedAt, timeZone)]),
  );
  const all = [...new Set(weekOfRecord.values())].sort();
  const [first, last] = [all[0], all.at(-1)];
  const every: string[] = [];
  for (
    let week = first;
    week !== undefined && last !== undefined && week <= last;
    week = addDays(week, 7)
  )
    every.push(week);
  const weeks = every.slice(-MAX_WEEKS);
  const shown = new Set(weeks);
  const byWeek = new Map<string, SavedRecord[]>();
  const counts = new Map<string, { week: string; series: string; value: number }>();
  for (const record of records) {
    const week = weekOfRecord.get(record.key);
    if (week === undefined || !shown.has(week)) continue;
    byWeek.set(week, [...(byWeek.get(week) ?? []), record]);
    const series = named.includes(group(record)) ? group(record) : OTHER;
    const cell = counts.get(`${week} ${series}`) ?? { week, series, value: 0 };
    cell.value += 1;
    counts.set(`${week} ${series}`, cell);
  }
  const earliest = records.reduce<number | null>(
    (least, record) => (least === null || record.savedAt < least ? record.savedAt : least),
    null,
  );
  return {
    points: [...counts.values()].map((cell, row) => ({
      label: cell.week,
      series: cell.series,
      value: cell.value,
      row,
    })),
    weeks,
    seriesOrder: [...named, OTHER],
    byWeek,
    total: records.length,
    since: earliest === null ? null : dayOf(earliest, timeZone),
    earlier: records.length - [...byWeek.values()].reduce((sum, held) => sum + held.length, 0),
  };
}

/** How one record was read, over what the usage log holds. */
export interface Asked {
  readonly record: SavedRecord;
  readonly asked: number;
  /** Times Mash's plugin showed it to an agent unasked. */
  readonly shown: number;
  /** The agents that asked, most first, with their counts. */
  readonly agents: readonly { readonly agent: string; readonly asked: number }[];
  readonly lastAskedAt: number | null;
}

/** Each record with its reads; a record nobody read has zero counts. */
export function askedRecords(data: MemoryData): readonly Asked[] {
  const byRecord = new Map<string, ReadCount[]>();
  for (const read of data.reads) byRecord.set(read.key, [...(byRecord.get(read.key) ?? []), read]);
  return data.records.map((record) => {
    const reads = byRecord.get(record.key) ?? [];
    const lasts = reads.flatMap((read) => (read.lastAskedAt === null ? [] : [read.lastAskedAt]));
    return {
      record,
      asked: reads.reduce((sum, read) => sum + read.asked, 0),
      shown: reads.reduce((sum, read) => sum + read.shown, 0),
      agents: reads
        .filter((read) => read.asked > 0)
        .map((read) => ({ agent: read.agent ?? "", asked: read.asked }))
        .sort((left, right) => right.asked - left.asked || left.agent.localeCompare(right.agent)),
      lastAskedAt: lasts.length ? Math.max(...lasts) : null,
    };
  });
}

export interface AskedChart {
  readonly points: readonly ChartPoint[];
  /** The records drawn, most asked first; a point's label is the record's key. */
  readonly top: readonly Asked[];
  /** Records asked for that have no bar, because only the first few are drawn. */
  readonly more: number;
  /** Records that still apply and that no agent asked for. */
  readonly never: readonly Asked[];
  readonly askedTotal: number;
  readonly shownTotal: number;
}

/** The records agents asked for most, each bar split by the agent that asked. */
export function askedChart(data: MemoryData): AskedChart {
  const all = askedRecords(data);
  const asked = all
    .filter((item) => item.asked > 0)
    .sort(
      (left, right) =>
        right.asked - left.asked || left.record.statement.localeCompare(right.record.statement),
    );
  const top = asked.slice(0, MAX_ASKED);
  let row = 0;
  return {
    points: top.flatMap((item) =>
      item.agents.map((agent) => ({
        label: item.record.key,
        series: agent.agent || "An unnamed program",
        value: agent.asked,
        row: row++,
      })),
    ),
    top,
    more: asked.length - top.length,
    never: all.filter((item) => item.asked === 0 && stands(item.record)),
    askedTotal: all.reduce((sum, item) => sum + item.asked, 0),
    shownTotal: all.reduce((sum, item) => sum + item.shown, 0),
  };
}

/** A statement short enough for a chart's axis. */
export function shortStatement(statement: string, length = 36): string {
  const line = statement.replace(/\s+/g, " ").trim();
  return line.length > length ? `${line.slice(0, length - 1).trimEnd()}…` : line;
}

export type AgeBinId = "recent" | "earlier" | "quiet" | "fresh" | "untold";
interface AgeBin {
  readonly id: AgeBinId;
  readonly label: string;
  readonly records: readonly Asked[];
}
export interface AgeBins {
  readonly bins: readonly AgeBin[];
  readonly total: number;
  /** The usage log reaches back 90 days, so "quiet for over 90 days" can be told. */
  readonly covered: boolean;
}

const binLabels: Readonly<Record<AgeBinId, string>> = {
  recent: "Asked for in the last 30 days",
  earlier: "Asked for 30 to 90 days ago",
  quiet: "Quiet for over 90 days",
  fresh: "Newer than 90 days, not asked for yet",
  untold: "Older than the usage log, not asked for since",
};

/**
 * Records that still apply, by how long since an agent asked for each or the
 * person saved, revised or confirmed it. "Quiet for over 90 days" is the
 * review queue's rule, and like the queue it is told only when the usage log
 * reaches back that far (a day of slack for its hourly pruning); until then
 * such a record is "older than the log", not quiet.
 */
export function ageBins(data: MemoryData, log: UsageLog | null, now: number): AgeBins {
  const covered =
    log !== null && log.since !== null && log.since <= now - 89 * DAY && log.recording !== false;
  const held = new Map<AgeBinId, Asked[]>();
  for (const item of askedRecords(data)) {
    if (!stands(item.record)) continue;
    const kept = Math.max(item.record.recordedAt, data.confirmed.get(item.record.key) ?? 0);
    const asked = item.lastAskedAt;
    const id: AgeBinId =
      asked !== null && asked > now - 30 * DAY
        ? "recent"
        : asked !== null && asked > now - 90 * DAY
          ? "earlier"
          : kept > now - 90 * DAY
            ? "fresh"
            : covered
              ? "quiet"
              : "untold";
    held.set(id, [...(held.get(id) ?? []), item]);
  }
  const order: readonly AgeBinId[] = ["recent", "earlier", covered ? "quiet" : "untold", "fresh"];
  const bins = order.map((id) => ({ id, label: binLabels[id], records: held.get(id) ?? [] }));
  return { bins, total: bins.reduce((sum, bin) => sum + bin.records.length, 0), covered };
}

/** Who made a recall that found nothing. */
export const missSeries = { asked: "An agent asked", shown: "Mash's plugin looked" } as const;

export interface MissChart {
  readonly points: readonly ChartPoint[];
  /** Projects by how many recalls found nothing there, most first. */
  readonly projects: readonly string[];
  readonly byProject: ReadonlyMap<string, readonly Miss[]>;
  readonly total: number;
}

/** Recalls that found nothing, by the project they looked in. */
export function missChart(misses: readonly Miss[]): MissChart {
  const byProject = new Map<string, Miss[]>();
  for (const miss of misses)
    byProject.set(miss.project, [...(byProject.get(miss.project) ?? []), miss]);
  const projects = [...byProject]
    .sort((left, right) => right[1].length - left[1].length || left[0].localeCompare(right[0]))
    .slice(0, MAX_ASKED)
    .map(([project]) => project);
  let row = 0;
  return {
    points: projects.flatMap((project) =>
      ([true, false] as const).flatMap((asked) => {
        const value = (byProject.get(project) ?? []).filter((miss) => miss.asked === asked).length;
        return value
          ? [
              {
                label: project,
                series: asked ? missSeries.asked : missSeries.shown,
                value,
                row: row++,
              },
            ]
          : [];
      }),
    ),
    projects,
    byProject,
    total: misses.length,
  };
}

/** How a recall was made, in words. */
export function missTool(miss: Miss): string {
  if (miss.tool === "session_start") return "Mash's plugin, at the start of a session";
  if (miss.tool === "file_hint") return "Mash's plugin, beside a file";
  return miss.agent ? `${agentLabel(miss.agent)} asked` : "An agent asked";
}

/** What the page says about the usage log, and whether read counts can be shown. */
export interface LogNote {
  /** "off": the service keeps no log and holds no read. "empty": it keeps one with nothing in it yet. */
  readonly state: "off" | "empty" | "counting";
  readonly text: string;
}

export function logNote(log: UsageLog | null, timeZone: string): LogNote {
  if (log?.since != null) {
    const since = dateLabel(log.since, timeZone);
    return {
      state: "counting",
      text:
        log.recording === false
          ? `Counted from the usage log's reads since ${since}. The log is off now, so nothing newer is counted.`
          : `Counted since ${since}, the oldest read the usage log holds.`,
    };
  }
  if (log?.recording === false)
    return {
      state: "off",
      text: "Mash is not keeping a usage log on this server, so it cannot say what agents asked for.",
    };
  return {
    state: "empty",
    text: "The usage log holds no read yet. What agents ask for is counted from now on.",
  };
}
