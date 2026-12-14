<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { untrack } from "svelte";
import type { ChartPoint } from "../lib/insightChart";
import { parseResult, runInsight } from "../lib/insights";
import { stableRead } from "../lib/queries";
import {
  activityPoints,
  activityQuery,
  hourTicks,
  type MonthSources,
  weekdays,
} from "../lib/reflectionCharts";
import { type ChatsSheet, hourChats, hourChatsQuery, hourName } from "../lib/reflectionChats";
import type { Period } from "../lib/reflectionPeriod";
import { type ReportDefinition, type ReportPage, readChart } from "../lib/reportDocuments";
import { onSeen } from "../lib/seen";
import ChartView from "./ChartView.svelte";
import QueryError from "./QueryError.svelte";
import ReflectionChats from "./ReflectionChats.svelte";

// When in the week the month's prompts were typed: the Insights heatmap of
// weekday by hour, in the period's own time zone, over the machines the
// month covers. It is read once it nears the screen, after the page's text.
// Pointing at a cell names it; clicking or tapping one lists the chats whose
// prompts fell in that hour.
interface Cell {
  readonly weekday: number;
  readonly hour: number;
  readonly prompts: number;
}
let {
  period,
  sources,
  scope,
  report,
  lazy = true,
  pointed = null,
}: {
  period: Period;
  sources: MonthSources;
  scope?: ReportDefinition["scope"];
  report?: { page: ReportPage; sectionId: string };
  lazy?: boolean;
  /** A cell pointed at from the start, and where; for stories. */
  pointed?: (Cell & { readonly x: number; readonly y: number }) | null;
} = $props();
let seen = $state(untrack(() => !lazy));
const reportKey = $derived(
  report
    ? [
        report.page.prepared.report.id,
        report.page.prepared.report.revision,
        report.page.prepared.scope_key,
        report.page.data.context.source_revision,
        report.sectionId,
      ]
    : null,
);
const activity = createQuery(() => ({
  ...stableRead,
  queryKey: [
    "insights",
    "reflection-activity",
    period.start,
    period.end,
    period.timeZone,
    sources?.map((source) => source.node) ?? null,
    scope,
    reportKey,
  ],
  enabled: seen,
  retry: false,
  queryFn: async ({ signal }: { signal: AbortSignal }) =>
    report
      ? parseResult(await readChart(report.page, report.sectionId, signal))
      : runInsight(activityQuery(period, sources, scope), signal),
}));
const points = $derived(activity.data ? activityPoints(activity.data) : []);
const total = $derived(points.reduce((sum, point) => sum + point.value, 0));

/** The weekday (Monday is 1), hour and prompts of the heatmap's mark. */
function cellOf(point: ChartPoint | null): Cell | null {
  const weekday = weekdays.indexOf(String(point?.series)) + 1;
  const hour = Number(point?.label);
  const prompts = Number(point?.value);
  return weekday > 0 && Number.isInteger(hour) && Number.isFinite(prompts)
    ? { weekday, hour, prompts }
    : null;
}
let hovered = $state<Cell | null>(untrack(() => pointed));
let pointer = $state(untrack(() => ({ x: pointed?.x ?? 0, y: pointed?.y ?? 0 })));
let hostWidth = $state(0);
let tipWidth = $state(0);
const tipLeft = $derived(Math.max(tipWidth / 2, Math.min(pointer.x, hostWidth - tipWidth / 2)));
let picked = $state<Cell | null>(null);
let sheetOpen = $state(false);
const zone = $derived(period.timeZone.replaceAll("_", " "));
const hour = createQuery(() => ({
  ...stableRead,
  queryKey: [
    "insights",
    "reflection-hour",
    period.start,
    period.end,
    period.timeZone,
    sources?.map((source) => source.node) ?? null,
    picked?.weekday,
    picked?.hour,
    scope,
    reportKey,
  ],
  enabled: picked !== null,
  retry: false,
  queryFn: async ({ signal }: { signal: AbortSignal }) =>
    picked
      ? report
        ? parseResult(
            await readChart(report.page, report.sectionId, signal, {
              weekday: picked.weekday,
              hour: picked.hour,
            }),
          )
        : runInsight(hourChatsQuery(period, sources, picked.weekday, picked.hour, scope), signal)
      : Promise.reject(new Error("Choose an hour.")),
}));
const sheet = $derived<ChatsSheet | null>(
  picked
    ? {
        title: hourName(picked.weekday, picked.hour),
        lede: `Chats with the ${picked.prompts === 1 ? "one prompt" : `${picked.prompts} prompts`} you typed at this hour in this period (${zone} time), the most first.`,
        chats: hour.data ? hourChats(hour.data) : null,
      }
    : null,
);
function pick(point: ChartPoint): void {
  const cell = cellOf(point);
  if (!cell || cell.prompts === 0) return;
  hovered = null;
  picked = cell;
  sheetOpen = true;
}
</script>

<svelte:window onkeydown={(event) => { if (event.key === "Escape") hovered = null; }} />

<figure class="month-activity" {@attach onSeen(() => (seen = true))}>
  <figcaption>Prompts you typed, by weekday and hour, in {zone} time</figcaption>
  <QueryError title="Could not read when you prompted" query={activity} />
  {#if activity.data}
    {#if total === 0}<p class="empty">No prompts in this period.</p>
    {:else}
      <div
        class="heat"
        role="presentation"
        bind:clientWidth={hostWidth}
        onpointermove={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          pointer = { x: event.clientX - box.left, y: event.clientY - box.top };
        }}
        onpointerleave={() => (hovered = null)}
      >
        <ChartView title="Prompts by weekday and hour" {points} kind="heatmap" height={190} showLegend={false} ticks={hourTicks} tooltip={false} onhover={(point) => (hovered = cellOf(point))} onitem={pick} />
        {#if hovered}
          <p class="tip" role="tooltip" bind:clientWidth={tipWidth} style:left="{tipLeft}px" style:top="{pointer.y}px">
            <b>{hourName(hovered.weekday, hovered.hour)} · {hovered.prompts === 0 ? "no prompts" : `${hovered.prompts} ${hovered.prompts === 1 ? "prompt" : "prompts"}`}</b>
            {#if hovered.prompts > 0}<span>Click for its chats</span>{/if}
          </p>
        {/if}
      </div>
    {/if}
  {:else if !activity.error}
    <div class="waiting" aria-hidden="true"></div>
  {/if}
</figure>
<ReflectionChats {sheet} error={hour.error?.message ?? ""} bind:open={sheetOpen} />

<style>
  .month-activity { display: grid; gap: 10px; margin: 0; min-width: 0; }
  figcaption { color: var(--text-muted); font-size: 12.5px; line-height: 1.5; }
  .empty { margin: 0; color: var(--text-faint); font-size: 12.5px; }
  .waiting { min-height: 190px; border-radius: var(--radius-4); background: var(--surface-well); }
  .heat { position: relative; min-width: 0; }
  .tip { position: absolute; z-index: 2; display: grid; gap: 2px; margin: 0; padding: 6px 9px; border-radius: var(--radius-4); background: var(--surface-raised); box-shadow: var(--shadow-float); color: var(--text-muted); font-size: 12px; line-height: 1.35; white-space: nowrap; pointer-events: none; transform: translate(-50%, calc(-100% - 12px)); }
  .tip b { color: var(--text-strong); font-weight: var(--weight-strong); font-variant-numeric: tabular-nums; }
</style>
