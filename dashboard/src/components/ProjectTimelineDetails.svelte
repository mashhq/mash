<script lang="ts">
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import Icon from "$lib/components/Icon.svelte";
import {
  type FocusChange,
  type ProjectPhase,
  phaseLabel,
  timelineCrossesYears,
  timelineDate,
  timelineEvidenceTime,
  timelineRange,
} from "../lib/projectTimeline";
import { chatHref } from "../lib/route.svelte";
import type { ThemePresentation } from "../lib/themeControls";
import { analysisZone } from "../lib/themeScope";
import type { ThemeResult } from "../lib/themes";
import { zoneName } from "../lib/zoneDays";

let {
  result,
  phase = null,
  marker = null,
  presentation,
  onpresentation,
}: {
  result: ThemeResult;
  phase?: ProjectPhase | null;
  marker?: FocusChange | null;
  presentation: ThemePresentation;
  onpresentation: (value: ThemePresentation) => void;
} = $props();
// The zone the analysis counted its days in, which its dates are labels in.
const zone = $derived(analysisZone(result.provenance.request));
let editing = $state(false);
let label = $state("");
let evidenceLimit = $state(30);
const showYears = $derived(
  timelineCrossesYears(
    Date.parse(result.phases?.coverage.start ?? ""),
    Date.parse(result.phases?.coverage.end ?? ""),
  ),
);
const title = $derived(
  phase
    ? phaseLabel(phase, presentation)
    : `Focus shifted to ${result.summaries.find((topic) => topic.id === marker?.to_topic_id)?.label ?? "another theme"}`,
);
const members = $derived(
  (phase?.unit_indices ?? marker?.unit_indices ?? []).flatMap((index) =>
    result.timelineUnits?.[index] ? [result.timelineUnits[index]] : [],
  ),
);
const topic = $derived(result.summaries.find((topic) => topic.id === phase?.topic_id));
$effect(() => {
  label = title;
  editing = false;
  evidenceLimit = 30;
});
function saveLabel(): void {
  if (!phase || !label.trim()) return;
  onpresentation({
    ...presentation,
    labels: [
      ...presentation.labels.filter((entry) => entry.signature !== phase.id),
      { signature: phase.id, label: label.trim() },
    ],
  });
  editing = false;
}
function restoreLabel(): void {
  if (phase)
    onpresentation({
      ...presentation,
      labels: presentation.labels.filter((entry) => entry.signature !== phase.id),
    });
  editing = false;
}
</script>

<section class="phase-details" aria-label="Selection details">
  <div class="eyebrow">
    <span>{phase ? "Suggested phase" : "Change in focus"}</span>
    {#if phase}
      <button type="button" class="btn sm" onclick={() => editing = !editing}>
        {editing ? "Cancel" : "Edit label"}
      </button>
    {/if}
  </div>
  {#if editing}
    <form onsubmit={(event) => { event.preventDefault(); saveLabel(); }}>
      <label>Phase label<input bind:value={label} maxlength="200" required /></label>
      <div>
        <button type="submit" class="btn p">Apply label</button>
        <button type="button" class="btn" onclick={restoreLabel}>Use suggestion</button>
      </div>
      <p>Save the view to keep your labels.</p>
    </form>
  {:else}
    <h3>{title}</h3>
  {/if}
  <p>{phase ? timelineRange(phase.start, phase.end, showYears) : marker ? timelineDate(marker.period, showYears) : ""} · {zoneName(zone)}</p>
  <p>{members.length} supporting {result.unit === "turn" ? "turns" : "conversations"}</p>
  {#if phase}
    <h4>Why this phase appears</h4>
    <p>This theme meets the activity threshold in {phase.activity.length} {result.phases?.interval === "day" ? "daily" : result.phases?.interval === "month" ? "monthly" : "weekly"} periods.</p>
    {#if topic?.keywords.length}<p class="keywords">{topic.keywords.slice(0, 6).join(" · ")}</p>{/if}
  {:else if marker}
    <h4>What changed</h4>
    <p>{result.summaries.find((topic) => topic.id === marker.from_topic_id)?.label ?? "The earlier theme"} gave way to a larger share of dialogue about {result.summaries.find((topic) => topic.id === marker.to_topic_id)?.label ?? "this theme"}.</p>
  {/if}
  <h4>Supporting conversations</h4>
  <div class="conversations">
    {#each members.slice(0, evidenceLimit) as member, index (`${member.ref.source_id}:${member.ref.chat_id}:${member.ref.turn_id ?? index}`)}
      {@const source = result.provenance.sources.find((source) => source.id === member.ref.source_id)}
      {@const observed = timelineEvidenceTime(member.timestamps, phase, marker, zone)}
      <a href={chatHref(member.ref.chat_id, source?.node ?? "", member.first_message_id ?? "")}>
        <strong><span>{member.title || "Untitled conversation"}</span><Icon icon={ArrowSquareOutIcon} size={14} /></strong>
        <small>{observed === null ? "Undated" : `Observed ${timelineDate(new Date(observed).toISOString(), showYears)}`} · {source?.node ?? member.ref.source_id}</small>
        <span class="open-link">{member.ref.turn_id && member.first_message_id ? "Open turn beginning" : "Open conversation beginning"}</span>
      </a>
    {/each}
    {#if !members.length}<p>No supporting conversations are available.</p>{/if}
    {#if members.length > evidenceLimit}
      <button class="btn" type="button" onclick={() => evidenceLimit += 30}>Show more supporting conversations</button>
    {/if}
  </div>
</section>

<style>
  .phase-details { padding: 22px; background: var(--surface-rail); border: var(--border-outline); border-radius: var(--radius-9); min-width: 0; }
  .eyebrow { display: flex; align-items: center; justify-content: space-between; gap: 12px; color: var(--text-muted); font-size: 12px; margin-bottom: 12px; }
  h3 { font-size: 24px; line-height: 1.2; letter-spacing: -0.025em; color: var(--text-strong); margin: 0 0 10px; overflow-wrap: anywhere; }
  h4 { margin: 24px 0 10px; font-size: 12px; font-weight: var(--weight-label); color: var(--text-muted); }
  p { color: var(--text-muted); font-size: 13px; line-height: 1.65; margin: 5px 0; }
  .keywords { color: var(--text-body); }
  .conversations { display: grid; gap: 8px; max-height: 450px; overflow: auto; }
  a { display: grid; gap: 6px; border: var(--border-outline); border-radius: var(--radius-7); padding: 14px; text-decoration: none; color: var(--text-body); font-size: 13px; }
  a:hover { background: var(--surface-hover); }
  a strong { display: flex; justify-content: space-between; gap: 10px; overflow-wrap: anywhere; }
  a strong span { display: -webkit-box; -webkit-line-clamp: 3; line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; }
  a small { color: var(--text-muted); font-size: 11px; }
  .open-link { color: var(--accent); font-size: 11px; }
  form, label { display: grid; gap: 8px; font-size: 12px; }
  form > div { display: flex; gap: 8px; flex-wrap: wrap; }
  input { width: 100%; padding: 10px; border: var(--border-strong); border-radius: var(--radius-field); background: var(--surface-field); color: var(--text-body); }
</style>
