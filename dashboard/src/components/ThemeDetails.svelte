<script lang="ts">
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import { chatHref } from "../lib/route.svelte";
import { defaultThemeControls, type ThemePresentation } from "../lib/themeControls";
import { scopeLabel, themePython } from "../lib/themeScope";
import type { ThemeResult } from "../lib/themes";
import Code from "./Code.svelte";

let {
  result,
  timeZone,
  previous,
  presentation,
  onclose,
  clusterLayout = "groups",
}: {
  result: ThemeResult;
  /** The home time zone the selection's days are shown in. */
  timeZone: string;
  previous: ThemeResult | null;
  presentation: ThemePresentation;
  onclose: () => void;
  clusterLayout?: "map" | "groups";
} = $props();
const controls = $derived(result.provenance.request.controls ?? defaultThemeControls());
const retired = $derived(
  result.kind === "topics" &&
    controls.categories.length === 0 &&
    controls.topic_algorithm !== "bertopic",
);
const projectionName = $derived(
  controls.projection === "tsne" ? "t-SNE" : controls.projection.toUpperCase(),
);
const counts = $derived([
  ["Selected", result.coverage.selected_units],
  ["Analysed", result.coverage.analysed_units],
  ["Subagents excluded", result.coverage.subagent_excluded_units],
  ["Empty after cleaning", result.coverage.cleaned_empty_units],
  ["Outside the focus", result.coverage.focus_excluded_units],
  [
    result.score_kind === "assignment" ? "Unassigned" : "Unclassified",
    result.coverage.unclassified_units,
  ],
  ["Sampled out", result.coverage.sampled_out_units],
  ["Repeated passages removed", result.preparation_changes.repeated_paragraphs],
  ["Runtime notices removed", result.preparation_changes.runtime_notices],
  ["Paths removed", result.preparation_changes.removed_paths],
  ["Words and phrases removed", result.preparation_changes.removed_terms],
] as const);
function qualified(value: ThemeResult): number {
  return value.summaries.filter((summary) => summary.qualification?.status !== "excluded").length;
}
function settings(value: ThemeResult): string {
  const control = value.provenance.request.controls ?? defaultThemeControls();
  return [
    value.text === "user" ? "Your messages" : "Full dialogue",
    control.exclude_subagents ? "Main chats" : "Including subagents",
    control.exclude_repeated_paragraphs
      ? "Repeated passages removed"
      : "Repeated passages included",
    control.exclude_runtime_notices ? "Runtime notices removed" : "Runtime notices included",
    `${control.qualification.min_chats}+ chats, ${control.qualification.min_days}+ days${value.score_kind === "assignment" ? ", assigned dialogue" : `, association ${control.qualification.min_weight}`}`,
    control.focus ? `Focus ${control.focus.description}` : "All subjects",
  ].join(" · ");
}
function representatives(value: ThemeResult) {
  return value.summaries
    .filter((summary) => summary.qualification?.status !== "excluded")
    .slice(0, 3)
    .flatMap((summary) => {
      const member = value.memberships[summary.id]?.[0];
      if (!member) return [];
      const node =
        value.provenance.sources.find((source) => source.id === member.ref.source_id)?.node ?? "";
      return [
        {
          id: summary.id,
          label: summary.label,
          title: member.title,
          href: chatHref(member.ref.chat_id, node, member.first_message_id ?? ""),
        },
      ];
    });
}
</script>

<Dialog.Root open onOpenChange={(open) => { if (!open) onclose(); }}><Dialog.Content class="w-[min(750px,96vw)] max-h-[90vh] overflow-auto p-6" aria-describedby={undefined}>
  <header><Dialog.Title>About this view</Dialog.Title><Dialog.Close class="btn icon" aria-label="Close analysis details"><Icon icon={XIcon} size={16} /></Dialog.Close></header>
  <p>{scopeLabel(result.provenance.request, timeZone)} · {result.text === "user" ? "Your messages" : "Full dialogue"}</p>
  <p>{result.provenance.algorithm} · {result.provenance.device}</p>
  {#if result.provenance.embedding_model}<p>{result.provenance.embedding_model}</p>{/if}
  {#if result.projection && !result.projection.fitted}<p>{result.projection.reason === "insufficient_units" ? "Too few chats or turns to fit a map." : "The embeddings have too little variation to fit a map."} Points share the centre until there is enough data.</p>{/if}
  <h3>Coverage</h3><dl>{#each counts as [label, value] (label)}<div><dt>{label}</dt><dd>{value.toLocaleString()}</dd></div>{/each}</dl>
  <h3>Effective settings</h3><dl><div><dt>Focus</dt><dd>{controls.focus?.description ?? "Everything selected"}</dd></div><div><dt>Supporting chats / days / projects</dt><dd>{controls.qualification.min_chats} / {controls.qualification.min_days} / {controls.qualification.min_projects}</dd></div>{#if result.score_kind !== "assignment"}<div><dt>Minimum association</dt><dd>{controls.qualification.min_weight}</dd></div>{/if}<div><dt>Random seed</dt><dd>{result.provenance.request.seed}</dd></div>{#if result.kind === "clusters"}<div><dt>Projection</dt><dd>{projectionName}</dd></div>{/if}{#if result.projection?.perplexity != null}<div><dt>Effective t-SNE perplexity</dt><dd>{result.projection.perplexity}</dd></div>{/if}</dl>
  {#if previous}<h3>Previous run and this run</h3><p>Both use the same source revisions. Selection and settings can differ.</p><div class="comparison">{#each [previous, result] as run, index (index)}<article><h4>{index === 0 ? "Previous" : "Current"}</h4><p>{scopeLabel(run.provenance.request, timeZone)}</p><p>{run.provenance.algorithm}</p><p>{settings(run)}</p><strong>{run.coverage.analysed_units} {run.unit}s · {qualified(run)} {run.kind === "topics" ? "qualified themes" : "groups"}</strong><p>{run.ungrouped_count} ungrouped · {run.coverage.unclassified_units} {run.score_kind === "assignment" ? "unassigned" : "unclassified"}</p><p>{run.summaries.filter((item) => item.qualification?.status !== "excluded").slice(0, 3).map((item) => item.label).join(" · ") || "No qualifying themes"}</p>{#each representatives(run) as evidence (evidence.id)}<a href={evidence.href}><strong>{evidence.label}</strong><span>{evidence.title}</span></a>{/each}</article>{/each}</div>{/if}
  <h3>Sources</h3>{#each result.provenance.sources as source (source.id)}<p>{source.node} · revision {source.revision} · {source.coverage}</p>{/each}
  <h3>{retired ? "Historical Python settings" : "Use the same settings in Python"}</h3>
  {#if retired}<p>These settings describe the saved result. NMF and LDA fitting has been retired, so rerunning them returns a retirement error.</p>{/if}
  <Code language="python" text={themePython(result, presentation, clusterLayout)} class="themedetails-code" />
</Dialog.Content></Dialog.Root>

<style>
  header { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 18px; }
  p { color: var(--text-muted); font-size: 13px; line-height: 1.65; overflow-wrap: anywhere; }
  h3 { margin: 26px 0 12px; font-size: 15px; }
  h4 { margin: 0 0 10px; }
  dl { display: grid; gap: 0; margin: 0; }
  dl > div { display: flex; justify-content: space-between; gap: 20px; padding: 9px 0; border-bottom: var(--border-divider); font-size: 13px; }
  dt { color: var(--text-muted); }
  dd { margin: 0; text-align: right; max-width: 65%; overflow-wrap: anywhere; }
  .comparison { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px; }
  article { padding: 16px; background: var(--surface-muted); border-radius: var(--radius-7); }
  article strong { font-size: 13px; }
  article a { display: grid; gap: 5px; padding: 10px 0; border-top: var(--border-divider); color: var(--text-body); font-size: 12px; text-decoration: none; }
  article a span { color: var(--text-muted); overflow-wrap: anywhere; }
  :global(.themedetails-code) { font: 11px/1.7 var(--type-mono); background: var(--surface-well); padding: 16px; border-radius: var(--radius-5); overflow: auto; }
  @media (max-width: 600px) { .comparison { grid-template-columns: 1fr; } }
</style>
