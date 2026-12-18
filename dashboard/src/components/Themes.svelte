<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import ArrowClockwiseIcon from "phosphor-svelte/lib/ArrowClockwiseIcon";
import CalendarBlankIcon from "phosphor-svelte/lib/CalendarBlankIcon";
import CaretDownIcon from "phosphor-svelte/lib/CaretDownIcon";
import ChatCircleIcon from "phosphor-svelte/lib/ChatCircleIcon";
import SlidersHorizontalIcon from "phosphor-svelte/lib/SlidersHorizontalIcon";
import TrashIcon from "phosphor-svelte/lib/TrashIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import { onDestroy, untrack } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import * as Select from "$lib/components/ui/select";
import { onChange } from "../lib/live";
import { stableRead } from "../lib/queries";
import {
  defaultThemePresentation,
  parseThemeControls,
  type ThemePresentation,
} from "../lib/themeControls";
import { sameThemeSources } from "../lib/themePresentation";
import { type SavedTheme, themeReportAction } from "../lib/themeReports";
import {
  analysisZone,
  defaultThemeOptions,
  sameThemeOptions,
  scopeLabel,
  startingThemeQualification,
  withClusterBudget,
} from "../lib/themeScope";
import {
  previewThemes,
  runThemes,
  type ThemeMember,
  type ThemeOptions,
  type ThemeResult,
} from "../lib/themes";
import ProjectTimeline from "./ProjectTimeline.svelte";
import QueryError from "./QueryError.svelte";
import ThemeCard from "./ThemeCard.svelte";
import ThemeResultView from "./ThemeResult.svelte";
import ThemeScope from "./ThemeScope.svelte";
import ThemeSettings from "./ThemeSettings.svelte";

let {
  timeline = false,
  historical = false,
  categoriesOnly = false,
  timeZone,
}: {
  timeline?: boolean;
  historical?: boolean;
  categoriesOnly?: boolean;
  /** The home time zone the scope's days are counted in; the page is made again when it changes. */
  timeZone: string;
} = $props();
const client = useQueryClient();
let options = $state(untrack(() => defaultThemeOptions("topics", timeZone)));
let initialized = false;
$effect(() => {
  if (initialized) return;
  initialized = true;
  if (timeline)
    options = {
      ...defaultThemeOptions("topics", timeZone),
      unit: "turn",
      timeline: { interval: "day", min_share: 0.15, min_units: 1 },
      limits: {
        max_units: 10_000,
        max_text_bytes: 8_000_000,
        timeout_ms: 120_000,
        max_response_bytes: 8_000_000,
      },
    };
});
let automaticQualification = $state(true);
let automaticTopicCount = $state(true);
let submitted = $state<ThemeOptions | null>(null);
let displayed = $state<ThemeResult | null>(null);
let previous = $state<ThemeResult | null>(null);
let presentation = $state(defaultThemePresentation());
let settingsOpen = $state(untrack(() => categoriesOnly));
let settingsSection = $state(untrack(() => (categoriesOnly ? "categories" : "")));
let sequence = $state(0);
let scopeOpen = $state(false);
let oneChat = $state(false);
let saving = $state(false);
let saveName = $state("");
let savePeriod = $state("fixed");
let days = $state(30);
let busy = $state(false);
let notice = $state("");
let failure = $state("");
let deleting = $state<SavedTheme | null>(null);
let generation = 0;
let lastAnalysis: ThemeResult | null = null;
const preparationEnabled = $derived(
  options.controls &&
    (options.controls.exclude_subagents ||
      options.controls.exclude_repeated_paragraphs ||
      options.controls.exclude_runtime_notices ||
      options.controls.exclude_paths ||
      options.controls.exclude_terms.length ||
      options.controls.focus),
);
const preview = createQuery(() => ({
  ...stableRead,
  enabled: !historical,
  queryKey: ["insights", "theme-preview", options],
  queryFn: ({ signal }: { signal: AbortSignal }) => previewThemes(options, signal),
}));
const analysis = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "themes", submitted, sequence],
  enabled: submitted !== null,
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    submitted ? runThemes(submitted, signal) : Promise.reject(new Error("Choose an analysis.")),
}));
const saved = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "theme-reports"],
  queryFn: ({ signal }: { signal: AbortSignal }) => themeReportAction({ action: "list" }, signal),
}));
const savedViews = $derived(
  (saved.data ?? []).filter((report) => !timeline || report.definition.analysis.timeline),
);
$effect(() => {
  if (analysis.data && analysis.data !== lastAnalysis) {
    lastAnalysis = analysis.data;
    previous =
      displayed && sameThemeSources(displayed.provenance.sources, analysis.data.provenance.sources)
        ? displayed
        : null;
    displayed = analysis.data;
  }
});
$effect(() =>
  onChange(() => {
    generation += 1;
    void client.cancelQueries({ queryKey: ["insights", "themes"] });
    submitted = null;
    displayed = null;
    previous = null;
    saving = false;
    busy = false;
    client.removeQueries({ queryKey: ["insights", "themes"] });
    void client.invalidateQueries({ queryKey: ["insights", "theme-preview"] });
    void client.invalidateQueries({ queryKey: ["insights", "theme-reports"] });
    notice = "History changed. Run your view again to see the current history.";
  }),
);
onDestroy(() => {
  generation += 1;
  void client.cancelQueries({ queryKey: ["insights", "themes"] });
});
function run(request: ThemeOptions): void {
  if (
    request.action === "clusters" ||
    (request.action === "topics" && !request.controls?.categories.length)
  ) {
    failure =
      "Ad hoc topic and cluster fitting has retired. Open stored topics for a new view; historical results keep their original methods and labels.";
    return;
  }
  if (categoriesOnly && (request.action !== "topics" || !request.controls?.categories.length)) {
    failure =
      "Add your categories before running this named analysis. Stored topics are available from Themes.";
    return;
  }
  const next = withClusterBudget(request);
  generation += 1;
  busy = false;
  options = next;
  submitted = next;
  sequence += 1;
  notice = "";
  failure = "";
}
function changeScope(next: ThemeOptions): void {
  generation += 1;
  void client.cancelQueries({ queryKey: ["insights", "themes"] });
  options = scopeDefaults(next);
  displayed = null;
  previous = null;
  submitted = null;
  busy = false;
  failure = "";
}
function scopeDefaults(next: ThemeOptions): ThemeOptions {
  if (!automaticQualification || !next.controls) return next;
  return {
    ...next,
    controls: {
      ...next.controls,
      qualification: startingThemeQualification(next.selection, analysisZone(next)),
    },
  };
}
function start(action: "topics" | "clusters"): void {
  const count = preview.data?.coverage.attempted_units ?? 8;
  run({
    ...options,
    action,
    timeline: timeline && action === "topics" ? (options.timeline ?? null) : null,
    topic_count:
      automaticTopicCount && options.topic_count !== "auto"
        ? Math.max(1, Math.min(8, count))
        : options.topic_count,
    ...(action === "clusters" && options.controls
      ? {
          controls: {
            ...options.controls,
            ...(options.action !== "clusters" ? { projection: "umap" as const } : {}),
            categories: [],
          },
          group_count: options.action === "clusters" ? options.group_count : ("auto" as const),
        }
      : {}),
  });
}
function newView(): void {
  displayed = null;
  previous = null;
  submitted = null;
  if (!timeline) options = { ...options, timeline: null };
}
function applySettings(next: ThemeOptions, nextPresentation: ThemePresentation): void {
  if (
    JSON.stringify(next.controls?.qualification) !== JSON.stringify(options.controls?.qualification)
  )
    automaticQualification = false;
  if (next.topic_count !== options.topic_count) automaticTopicCount = false;
  presentation = nextPresentation;
  const changed = !sameThemeOptions(next, options);
  options = next;
  if (displayed && changed) run(next);
}
function reanalyse(members: readonly ThemeMember[], action: "topics" | "clusters"): void {
  const refs = members.map((member) => member.ref);
  const selection =
    (displayed?.unit ?? options.unit) === "turn"
      ? { turns: refs }
      : { chats: refs.map(({ source_id, chat_id }) => ({ source_id, chat_id })) };
  const next: ThemeOptions = {
    ...(displayed?.provenance.request ?? options),
    action,
    timeline: action === "topics" ? (options.timeline ?? null) : null,
    selection,
    topic_count: options.topic_count === "auto" ? "auto" : Math.max(1, Math.min(8, refs.length)),
    ...(action === "clusters" && displayed?.kind !== "clusters"
      ? {
          group_count: "auto" as const,
          controls: {
            ...parseThemeControls(options.controls),
            cluster_algorithm: "auto" as const,
            projection: "umap" as const,
            categories: [],
          },
        }
      : {}),
  };
  displayed = null;
  run(scopeDefaults(next));
}
async function reportAction(
  action: "get" | "refresh" | "delete",
  report: SavedTheme,
): Promise<void> {
  const current = generation;
  busy = true;
  failure = "";
  try {
    let response = await themeReportAction(
      action === "get"
        ? { action, id: report.id }
        : { action, id: report.id, expected_revision: report.revision },
      AbortSignal.timeout(120_000),
    );
    if (generation !== current) return;
    const opened = response[0];
    if (action === "get" && opened && !opened.result && !historical) {
      response = await themeReportAction(
        { action: "refresh", id: opened.id, expected_revision: opened.revision },
        AbortSignal.timeout(120_000),
      );
      if (generation !== current) return;
    }
    if (action === "delete") deleting = null;
    else {
      const saved = response[0];
      if (saved) {
        automaticQualification = false;
        automaticTopicCount = false;
        options = saved.definition.analysis;
        presentation = saved.definition.analysis_presentation ?? defaultThemePresentation();
        previous = null;
        displayed = saved.result;
        notice =
          saved.needs_refresh || !saved.result
            ? historical
              ? "This historical result is unavailable. Its original definition is preserved; retired fitting cannot refresh it."
              : "Refresh this saved chart to analyse the current history."
            : "";
      }
    }
    await client.invalidateQueries({ queryKey: ["insights", "theme-reports"] });
  } catch (reason) {
    if (generation !== current) return;
    failure = reason instanceof Error ? reason.message : "Could not open this view.";
  } finally {
    if (generation === current) busy = false;
  }
}
async function save(): Promise<void> {
  if (!displayed) return;
  const current = generation;
  busy = true;
  failure = "";
  try {
    await themeReportAction(
      {
        action: "save",
        definition: {
          name: saveName,
          collection: timeline ? "Project timelines" : "Themes",
          analysis: displayed.provenance.request,
          analysis_presentation: presentation,
          sql: null,
          parameters: {},
          period: savePeriod === "rolling" ? { mode: "rolling", days } : null,
          // Saved charts count their days in the home time zone too.
          time_zone: timeZone,
          chart: null,
          show_legend: true,
          refresh: "manual",
        },
      },
      AbortSignal.timeout(30_000),
    );
    if (generation !== current) return;
    saving = false;
    notice = `Saved “${saveName}”. Refresh it whenever you want an updated result.`;
    await client.invalidateQueries({ queryKey: ["insights", "theme-reports"] });
  } catch (reason) {
    if (generation !== current) return;
    failure = reason instanceof Error ? reason.message : "Could not save this view.";
  } finally {
    if (generation === current) busy = false;
  }
}
</script>

<section class="themes">
  {#if notice}<p class="notice" role="status">{notice}</p>{/if}
  {#if failure}<p class="notice" role="alert">{failure}</p>{/if}
  <QueryError title="Could not analyse this selection" query={analysis} />
  {#if analysis.isFetching}<div class="running" role="status"><strong>{submitted?.action === "topics" ? "Finding recurring themes…" : "Finding related chats…"}</strong><p>Reading the selected dialogue on this machine.</p><button class="btn" type="button" onclick={() => { void client.cancelQueries({ queryKey: ["insights", "themes"] }); notice = "Analysis cancelled."; }}>Cancel</button></div>{/if}
  {#if displayed && (timeline || displayed.provenance.request.timeline)}<ProjectTimeline result={displayed} {timeZone} {presentation} onpresentation={(next) => presentation = next} onsettings={() => { settingsSection = ""; settingsOpen = true; }} busy={analysis.isFetching || busy} onback={newView} onrefresh={run} onchange={() => scopeOpen = true} onsave={() => { saveName = "My project timeline"; saving = true; }} />
  {:else if displayed}<ThemeResultView result={displayed} {timeZone} {previous} {presentation} onpresentation={(next) => presentation = next} onsettings={() => { settingsSection = ""; settingsOpen = true; }} busy={analysis.isFetching || busy} onback={newView} onrefresh={run} onchange={() => scopeOpen = true} onsave={() => { saveName = displayed?.kind === "topics" ? "My recurring themes" : "Related chats"; saving = true; }} onanalyse={reanalyse} />
  {:else}
    {#if historical}<p>Historical results retain their original method and labels. Retired fitting cannot be refreshed; use stored topics for a new view.</p>{:else}
    <header><h2>{timeline ? "Project timeline" : "Themes"}</h2><p>{timeline ? "Follow how your project’s focus changed, with the conversations behind each phase." : "See what you keep coming back to, and find the conversations that belong together."}</p></header>
    <button class="scope btn" type="button" onclick={() => { oneChat = false; scopeOpen = true; }}><Icon icon={CalendarBlankIcon} size={16} /><span>{scopeLabel(options, timeZone)}</span>{#if preview.data}<small>{preview.data.coverage.selected_units.toLocaleString()} {options.unit}s</small>{/if}<Icon icon={CaretDownIcon} size={14} /></button>
    <div class="refine"><button class="btn" type="button" onclick={() => { settingsSection = ""; settingsOpen = true; }}><Icon icon={SlidersHorizontalIcon} size={16} />Refine</button><button class="btn" type="button" onclick={() => { options = { ...options, action: "topics" }; settingsSection = "categories"; settingsOpen = true; }}>Use my categories</button>{#if options.controls?.categories.length}<span>{options.controls.categories.length} categories configured</span>{/if}</div>
    <QueryError title="Could not check the selection" query={preview} />
    {#if timeline && preview.isFetching}<p role="status">Checking selected conversations…</p>{/if}
    {#if preview.data?.coverage.attempted_units === 0}<p class="notice">No usable dialogue in this selection. Try a wider date range or another chat.</p>{/if}
    {#if preparationEnabled && preview.data}<p>{preview.data.coverage.attempted_units} {options.unit}s ready to analyse{options.controls?.focus ? " before the focus filter" : ""}. {preview.data.coverage.subagent_excluded_units} subagent {options.unit}s excluded. {preview.data.preparation_changes.repeated_paragraphs} repeated passages removed. {preview.data.preparation_changes.runtime_notices} runtime notices removed.</p>{/if}
    {#if timeline}<div><button class="btn p" type="button" disabled={analysis.isFetching || preview.isFetching || preview.data?.coverage.attempted_units === 0} onclick={() => start("topics")}>{analysis.isFetching ? "Building timeline…" : "Build timeline"}</button></div>
    {:else}<div class="cards"><ThemeCard kind="topics" categories={categoriesOnly || !!options.controls?.categories.length} disabled={(categoriesOnly && !options.controls?.categories.length) || analysis.isFetching || preview.isFetching || preview.data?.coverage.attempted_units === 0} onclick={() => start("topics")} />{#if !categoriesOnly}<ThemeCard kind="clusters" unit={options.unit} disabled={analysis.isFetching || preview.isFetching || preview.data?.coverage.attempted_units === 0} onclick={() => start("clusters")} />{/if}</div>
    <div class="one-chat"><Icon icon={ChatCircleIcon} size={22} /><div><strong>Explore one conversation</strong><p>Find the themes and related turns inside a chat.</p></div><button class="btn" type="button" onclick={() => { oneChat = true; scopeOpen = true; }}>Choose a chat</button></div>{/if}
    {/if}
    <section class="saved"><h3>Saved charts</h3><QueryError title="Could not load saved charts" query={saved} />{#if saved.isPending}<p role="status">Loading saved charts…</p>{:else if !savedViews.length}<p>No historical charts saved.</p>{:else}<div class="saved-grid">{#each savedViews as report (report.id)}<article><div class="saved-title"><h4>{report.definition.name}</h4><button class="btn icon sm" type="button" aria-label={`Delete ${report.definition.name}`} disabled={busy} onclick={() => deleting = report}><Icon icon={TrashIcon} size={15} /></button></div><p>{report.definition.analysis.timeline ? "Project timeline" : report.definition.analysis.action === "topics" ? "Recurring themes" : "Related chats"} · {report.definition.analysis.text === "user" ? "Your messages" : "Full dialogue"}</p><p>{report.definition.period?.mode === "rolling" ? `Last ${report.definition.period.days} days` : scopeLabel(report.definition.analysis, timeZone)}</p><small>{report.needs_refresh ? "Needs a current compatible result" : `Updated ${new Date(report.updated_at).toLocaleDateString()}`}</small><div class="saved-actions"><button class="btn" type="button" disabled={busy} onclick={() => void reportAction("get", report)}>Open</button>{#if !historical}<button class="btn" type="button" disabled={busy} onclick={() => void reportAction("refresh", report)}><Icon icon={ArrowClockwiseIcon} size={15} />Refresh</button>{/if}</div></article>{/each}</div>{/if}</section>
  {/if}
</section>

{#if scopeOpen}<ThemeScope {options} {timeZone} sources={preview.data?.sources ?? displayed?.provenance.sources ?? []} {oneChat} onclose={() => scopeOpen = false} onchange={changeScope} />{/if}
{#if settingsOpen}<ThemeSettings {options} {presentation} {categoriesOnly} initialSection={settingsSection} onapply={applySettings} onclose={() => settingsOpen = false} />{/if}
<Dialog.Root bind:open={saving}><Dialog.Content class="w-[min(480px,96vw)] p-6" aria-describedby={undefined}><div class="saved-title"><Dialog.Title>Save this chart</Dialog.Title><Dialog.Close class="btn icon" aria-label="Close save chart"><Icon icon={XIcon} size={16} /></Dialog.Close></div><form onsubmit={(event) => { event.preventDefault(); void save(); }}><label>Name<input bind:value={saveName} required maxlength="160" /></label><label>Date range<Select.Root type="single" bind:value={savePeriod}><Select.Trigger aria-label="Saved date range">{savePeriod === "rolling" ? "Rolling window" : "Keep this selection"}</Select.Trigger><Select.Content><Select.Item value="fixed" label="Keep this selection" /><Select.Item value="rolling" label="Rolling window" /></Select.Content></Select.Root></label>{#if savePeriod === "rolling"}<label>Last days<input type="number" min="1" max="36500" bind:value={days} required /></label>{/if}<p>Saved charts keep your selection and settings. Refresh runs them against the current history.</p>{#if failure}<p role="alert">{failure}</p>{/if}<button class="btn p" type="submit" disabled={busy}>{busy ? "Saving…" : "Save chart"}</button></form></Dialog.Content></Dialog.Root>
<Dialog.Root open={deleting !== null} onOpenChange={(open) => { if (!open) deleting = null; }}><Dialog.Content class="w-[min(460px,96vw)] p-6" aria-describedby={undefined}><Dialog.Title>Delete “{deleting?.definition.name}”?</Dialog.Title><p>This removes the saved selection and settings.</p><div class="saved-actions"><Dialog.Close class="btn">Cancel</Dialog.Close><button class="btn p" type="button" disabled={busy} onclick={() => { if (deleting) void reportAction("delete", deleting); }}>Delete view</button></div></Dialog.Content></Dialog.Root>

<style>
  .themes { display: grid; gap: 24px; min-width: 0; }
  .refine { display: flex; align-items: center; flex-wrap: wrap; gap: 10px; }
  .refine span { color: var(--text-muted); font-size: 13px; }
  h2 { font-size: 32px; letter-spacing: -0.04em; margin: 0 0 10px; }
  header p { max-width: 620px; font-size: 15px; line-height: 1.65; }
  p { color: var(--text-muted); line-height: 1.6; font-size: 13px; margin: 0; }
  .scope { width: fit-content; max-width: 100%; border-radius: var(--radius-pill); gap: 10px; min-height: 42px; }
  .scope span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  small { font-size: 12px; color: var(--text-faint); }
  .cards, .saved-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 20px; }
  .one-chat { display: flex; align-items: center; gap: 16px; padding: 18px 0 26px; border-bottom: var(--border-divider); }
  .one-chat > div { flex: 1; }
  .one-chat strong { font-size: 14px; }
  .one-chat p { margin-top: 5px; }
  h3 { font-size: 19px; margin: 0 0 18px; }
  h4 { font-size: 16px; margin: 0; }
  .saved-grid article { padding: 20px; background: var(--surface-raised); border: var(--border-outline); border-radius: var(--radius-9); }
  .saved-title { display: flex; align-items: center; justify-content: space-between; gap: 12px; margin-bottom: 12px; }
  .saved-grid p { margin-bottom: 6px; }
  .saved-actions { display: flex; gap: 8px; margin-top: 20px; }
  .saved-actions > * { flex: 1; }
  .notice, .running { padding: 16px; border-radius: var(--radius-7); background: var(--surface-muted); }
  .running { display: grid; gap: 10px; justify-items: start; }
  form { display: grid; gap: 18px; }
  label { display: grid; gap: 7px; color: var(--text-muted); font-size: 13px; }
  input { padding: 10px 12px; color: var(--text-body); background: var(--surface-field); border: var(--border-strong); border-radius: var(--radius-field); }
  @media (max-width: 700px) { .cards, .saved-grid { grid-template-columns: 1fr; } .one-chat { flex-wrap: wrap; } .one-chat button { width: 100%; } .scope small { display: none; } }
</style>
