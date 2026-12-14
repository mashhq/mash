<script lang="ts">
import type { ReflectionContext } from "../lib/reflection";
import { topicsOf } from "../lib/reflection";
import { contextFacts } from "../lib/reflectionFacts";
import type { SectionContent } from "../lib/reportDocuments";
import ReflectionAutomations from "./ReflectionAutomations.svelte";
import ReflectionFriction from "./ReflectionFriction.svelte";
import ReflectionObservations from "./ReflectionObservations.svelte";
import ReflectionPriorities from "./ReflectionPriorities.svelte";
import ReflectionProjects from "./ReflectionProjects.svelte";
import ReflectionQuestions from "./ReflectionQuestions.svelte";
import ReflectionTopics from "./ReflectionTopics.svelte";

let { content, context }: { content: SectionContent; context: ReflectionContext } = $props();
</script>

{#if content.kind === "summary"}
  <section class="card summary"><h2>{content.headline}</h2><p>{content.summary}</p></section>
{:else if content.kind === "topics"}
  <ReflectionTopics topics={topicsOf(context, content)} facts={contextFacts(context)} {context} periodName="period" />
{:else if content.kind === "priorities"}
  <ReflectionPriorities areas={content.areas} {context} periodName="period" />
{:else if content.kind === "observations"}
  <ReflectionObservations observations={content.observations} {context} />
{:else if content.kind === "projects"}
  <ReflectionProjects projects={content.projects} {context} />
{:else if content.kind === "friction"}
  <ReflectionFriction frictions={content.frictions} {context} />
{:else if content.kind === "automations"}
  <ReflectionAutomations automations={content.automations} {context} />
{:else if content.kind === "questions"}
  <ReflectionQuestions questions={content.questions} />
{:else if content.kind === "time_pattern"}
  <section class="card summary"><h2>A pattern in your time</h2><p>{content.time_pattern ?? "No distinct time pattern in this period."}</p></section>
{/if}

<style>
  .summary { display: grid; gap: 12px; }
  h2 { margin: 0; color: var(--text-strong); font-size: 20px; line-height: 1.35; }
  p { margin: 0; color: var(--text-muted); line-height: 1.65; white-space: pre-wrap; }
</style>
