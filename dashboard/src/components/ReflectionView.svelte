<script lang="ts">
import ChartBarIcon from "phosphor-svelte/lib/ChartBarIcon";
import Icon from "$lib/components/Icon.svelte";
import type { Reflection } from "../lib/api";
import { topicsOf } from "../lib/reflection";
import { monthSources } from "../lib/reflectionCharts";
import { contextFacts, type Facts } from "../lib/reflectionFacts";
import type { Period } from "../lib/reflectionPeriod";
import { sectionIcons } from "../lib/reflectionTints";
import CommandCopy from "./CommandCopy.svelte";
import ReflectionActivity from "./ReflectionActivity.svelte";
import ReflectionAutomations from "./ReflectionAutomations.svelte";
import ReflectionFooter from "./ReflectionFooter.svelte";
import ReflectionFriction from "./ReflectionFriction.svelte";
import ReflectionIndex from "./ReflectionIndex.svelte";
import ReflectionLeaned from "./ReflectionLeaned.svelte";
import ReflectionMap from "./ReflectionMap.svelte";
import ReflectionNumbers from "./ReflectionNumbers.svelte";
import ReflectionObservations from "./ReflectionObservations.svelte";
import ReflectionPeriod from "./ReflectionPeriod.svelte";
import ReflectionPriorities from "./ReflectionPriorities.svelte";
import ReflectionProjects from "./ReflectionProjects.svelte";
import ReflectionQuestions from "./ReflectionQuestions.svelte";
import ReflectionSettled from "./ReflectionSettled.svelte";
import ReflectionTopics from "./ReflectionTopics.svelte";
import ReflectionWrite from "./ReflectionWrite.svelte";
import TopicTile from "./TopicTile.svelte";

// "Your month" as it is drawn: the period, the written part or how its
// writing stands, and the facts Mash counts. Without the Insights runtime only the
// facts SQL can count are shown, with how to install it. On a phone the
// sections are one column, in reading order: what the month went to, what
// it prioritized, where you work well and your habits by project, then
// what the month settled in memory, friction and fixes, what you keep asking
// for, questions and the pattern in your time. Wider, the last four sit
// beside the rest. Two Insights pictures sit in the sections they show:
// the week's hours by the pattern in your time, and the month's map of
// chats under what you worked on. They cover the period and the
// machines the reflection read, and load after the text, once near the screen.
let {
  period,
  choices,
  reflection,
  facts = null,
  runtimeMissing = "",
  mashy,
  refused = "",
  refreshing = false,
  lazyCharts = true,
  onperiod,
  onwrite,
  onrefresh,
}: {
  period: Period;
  choices: readonly Period[];
  reflection: Reflection | null;
  /** The facts counted without the runtime, when `reflection` is null. */
  facts?: Facts | null;
  /** Why there is no reflection: the server's word that the runtime is missing. */
  runtimeMissing?: string;
  /** Whether Mashy is set up and on. */
  mashy: boolean;
  /** Why the server would not start writing, when it would not. */
  refused?: string;
  refreshing?: boolean;
  /** Whether the pictures wait to be near the screen; a story draws them at once. */
  lazyCharts?: boolean;
  onperiod: (period: Period) => void;
  onwrite: () => void;
  onrefresh: () => void;
} = $props();
const writeup = $derived(reflection?.writeup ?? null);
const shown = $derived(reflection ? contextFacts(reflection.context) : facts);
const topics = $derived(reflection && writeup ? topicsOf(reflection.context, writeup) : null);
const sources = $derived(monthSources(reflection?.context ?? null));
// Memory the month saved, replaced or withdrew; a month with none has no section.
const settled = $derived.by(() => {
  const memory = reflection?.context.memory ?? null;
  return memory && memory.saved + memory.changes + memory.endings > 0 ? memory : null;
});
// The records agents asked for most; none without a usage log for the month.
const leaned = $derived(reflection?.context.memory?.leaned_on ?? []);
// The map colours topics in the order the list shows them, largest first.
const mapTopics = $derived(
  writeup ? [...writeup.topics].sort((a, b) => (b.share ?? -1) - (a.share ?? -1)) : null,
);
// The sections the page shows, in phone reading order, for the row under
// the heading. A month with only the counted facts is short and has none.
const sections = $derived(
  [
    { id: "reflection-worked", label: "Worked on", shown: shown !== null },
    { id: "reflection-priorities", label: "Priorities", shown: Boolean(writeup?.areas.length) },
    {
      id: "reflection-well",
      label: "Where you work well",
      shown: Boolean(reflection && writeup?.observations.length),
    },
    {
      id: "reflection-habits",
      label: "Habits",
      shown: Boolean(reflection && writeup?.projects.length),
    },
    { id: "reflection-settled", label: "Settled", shown: settled !== null },
    { id: "reflection-leaned", label: "Leaned on", shown: leaned.length > 0 },
    {
      id: "reflection-friction",
      label: "Friction",
      shown: Boolean(reflection && writeup?.frictions.length),
    },
    {
      id: "reflection-asks",
      label: "Keep asking",
      shown: Boolean(reflection && writeup?.automations.length),
    },
    { id: "reflection-questions", label: "Reflect", shown: Boolean(writeup?.questions.length) },
    { id: "reflection-pattern", label: "Time", shown: shown !== null },
  ].filter((section) => section.shown),
);
</script>

{#snippet pattern()}
  <section class="card pattern" style:order="12" aria-labelledby="reflection-pattern">
    <h2 class="eyebrow" id="reflection-pattern">A pattern in your time</h2>
    {#if writeup?.time_pattern}<p><TopicTile icon={writeup.time_pattern_icon} fallback={sectionIcons.time} /><span>{writeup.time_pattern}</span></p>{/if}
    <ReflectionActivity {period} {sources} lazy={lazyCharts} />
  </section>
{/snippet}

<div class="month">
  <header><h1 class="eyebrow">Your month</h1><ReflectionPeriod {choices} value={period} onchange={onperiod} /></header>
  {#if writeup && sections.length > 2}<ReflectionIndex {sections} />{/if}
  <div class="m-cols">
    <div class="m-col">
      {#if runtimeMissing}
        <section class="card runtime" style:order="1" aria-labelledby="reflection-runtime">
          <h2 id="reflection-runtime"><Icon icon={ChartBarIcon} size={18} />Install Insights to reflect on your month</h2>
          <p>{runtimeMissing}</p>
          <p>The numbers below need only Mash. What you worked on, where you work well and what to try next are read by the Insights runtime. Run this on the computer that runs the Mash service:</p>
          <CommandCopy text="mash insights install" />
        </section>
      {:else if writeup}
        <section class="card hero" style:order="1" aria-labelledby="reflection-headline"><h2 id="reflection-headline">{writeup.headline}</h2><p>{writeup.summary}</p></section>
      {/if}
      {#if reflection && (reflection.state !== "current" || !writeup)}
        <div style:order="2"><ReflectionWrite {period} {mashy} stale={reflection.state === "stale"} chats={reflection.context.read.chats} writing={reflection.writing} {refused} {onwrite} /></div>
      {/if}
      {#if shown}
        <div style:order="3"><ReflectionNumbers facts={shown} /></div>
        <div style:order="4">
          <ReflectionTopics {topics} facts={shown} context={reflection?.context ?? null}>
            {#if reflection}
              {#key period.start}
                <ReflectionMap {period} {sources} topics={mapTopics} lazy={lazyCharts} />
              {/key}
            {/if}
          </ReflectionTopics>
        </div>
      {/if}
      {#if writeup?.areas.length}
        <div style:order="5"><ReflectionPriorities areas={writeup.areas} context={reflection?.context ?? null} /></div>
      {/if}
      {#if reflection && writeup?.observations.length}
        <div style:order="6"><ReflectionObservations observations={writeup.observations} context={reflection.context} /></div>
      {/if}
      {#if reflection && writeup?.projects.length}
        <div style:order="7"><ReflectionProjects projects={writeup.projects} context={reflection.context} /></div>
      {/if}
      {#if settled}
        <div style:order="8"><ReflectionSettled memory={settled} timeZone={period.timeZone} context={reflection?.context ?? null} /></div>
      {/if}
      {#if leaned.length}
        <div style:order="8"><ReflectionLeaned {leaned} /></div>
      {/if}
      <div style:order="13"><ReflectionFooter read={reflection?.context.read ?? null} {writeup} storageKey="mash.reflection.helpful.{period.start}" timeZone={period.timeZone} {refreshing} {onrefresh} /></div>
    </div>
    {#if shown}
      <div class="m-col">
        {#if reflection && writeup?.frictions.length}<div style:order="9"><ReflectionFriction frictions={writeup.frictions} context={reflection.context} /></div>{/if}
        {#if reflection && writeup?.automations.length}<div style:order="10"><ReflectionAutomations automations={writeup.automations} context={reflection.context} /></div>{/if}
        {#if writeup?.questions.length}<div style:order="11"><ReflectionQuestions questions={writeup.questions} /></div>{/if}
        {@render pattern()}
      </div>
    {/if}
  </div>
</div>

<style>
  .month { display: grid; gap: 16px; container-type: inline-size; }
  header { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  h1 { margin: 0; }
  .m-cols { display: flex; flex-direction: column; gap: 14px; }
  .m-col { display: contents; }
  /* A section the index scrolls to stops below the sticky top bar. */
  .month :global(section) { scroll-margin-top: 68px; }
  .hero h2 { margin: 0 0 8px; font-size: 26px; line-height: 1.2; letter-spacing: -0.03em; color: var(--text-strong); text-wrap: balance; }
  .hero p, .runtime p, .pattern p { margin: 0; color: var(--text-muted); font-size: 15px; line-height: 1.6; }
  .runtime { display: grid; gap: 10px; }
  .runtime h2 { display: flex; align-items: center; gap: 8px; margin: 0; font-size: 17px; color: var(--text-strong); }
  .runtime p { font-size: 13.5px; }
  .pattern { display: grid; gap: 12px; }
  .pattern h2 { margin: 0; }
  .pattern p { display: flex; align-items: center; gap: 12px; color: var(--text-body); }
  .pattern p > span:last-child { min-width: 0; }
  @container (min-width: 900px) {
    .m-cols { display: grid; grid-template-columns: minmax(0, 3fr) minmax(0, 2fr); align-items: start; gap: 16px; }
    .m-col { display: flex; flex-direction: column; gap: 14px; }
    .m-cols:has(> .m-col:only-child) { grid-template-columns: minmax(0, 1fr); max-width: 760px; }
  }
  @media (max-width: 600px) { .hero h2 { font-size: 22px; } }
</style>
