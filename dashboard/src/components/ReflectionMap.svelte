<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { untrack } from "svelte";
import { stableRead } from "../lib/queries";
import { type MonthSources, monthTopicSelection } from "../lib/reflectionCharts";
import type { Period } from "../lib/reflectionPeriod";
import { type ReportPage, readChart } from "../lib/reportDocuments";
import { chatHref } from "../lib/route.svelte";
import { onSeen } from "../lib/seen";
import { parseStoredTopics, readStoredTopics, topicMembers } from "../lib/storedTopics";
import QueryError from "./QueryError.svelte";
import TopicMap from "./TopicMap.svelte";

let {
  period,
  sources,
  report,
  lazy = true,
}: {
  period: Period;
  sources: MonthSources;
  report?: { page: ReportPage; sectionId: string };
  lazy?: boolean;
} = $props();
let seen = $state(untrack(() => !lazy));
let selected = $state<string | null>(null);
const selection = $derived(monthTopicSelection(period, sources));
const topics = createQuery(() => ({
  ...stableRead,
  queryKey: [
    "insights",
    "reflection-map",
    selection,
    report
      ? [
          report.page.prepared.report.id,
          report.page.prepared.report.revision,
          report.page.prepared.scope_key,
          report.page.data.context.source_revision,
          report.sectionId,
        ]
      : null,
  ],
  enabled: seen,
  retry: false,
  queryFn: async ({ signal }: { signal: AbortSignal }) =>
    report
      ? parseStoredTopics(await readChart(report.page, report.sectionId, signal))
      : readStoredTopics(selection, signal),
}));
const chosen = $derived(topics.data?.topics.find((topic) => topic.id === selected));
const chats = $derived(
  topics.data && chosen
    ? [
        ...new Map(
          topicMembers(topics.data, chosen.id).map((member) => [
            JSON.stringify([member.source_id, member.chat_id]),
            member,
          ]),
        ).values(),
      ]
    : [],
);
</script>

<figure class="month-map grid min-w-0 gap-3" {@attach onSeen(() => (seen = true))}>
  <figcaption class="text-sm text-(--text-muted)">Explore the stored dialogue topics for this period. Select a topic to open its chats.</figcaption>
  <QueryError title="Could not read this period’s stored topics" query={topics} />
  {#if topics.isFetching && !topics.data}
    <p role="status">Reading stored topics…</p>
  {:else if topics.data?.topics.length}
    <TopicMap result={topics.data} onSelect={(id) => selected = id} />
    <ul class="flex flex-wrap gap-2" aria-label="Stored topics">
      {#each topics.data.topics.filter((topic) => topic.parent_id === null) as topic (topic.id)}
        <li><button class="btn sm" type="button" aria-pressed={selected === topic.id} onclick={() => selected = topic.id}>{topic.title ?? "Unnamed topic"}</button></li>
      {/each}
    </ul>
    {#if chosen}
      <section aria-label="Chats in this topic">
        <h3 class="text-sm font-semibold">{chosen.title ?? "Unnamed topic"}</h3>
        <ul class="grid gap-1">
          {#each chats as member (JSON.stringify([member.source_id, member.chat_id]))}
            <li><a class="text-(--text-strong) decoration-(--link-line) underline" href={chatHref(member.chat_id, member.node, member.message_ids[0] ?? "")}>{member.title || "Untitled chat"}</a></li>
          {/each}
        </ul>
      </section>
    {/if}
  {:else if topics.data}
    <p>No stored topics cover this period yet.</p>
  {:else if !topics.error}
    <div class="min-h-60 rounded-(--radius-4) bg-(--surface-well)" aria-hidden="true"></div>
  {/if}
</figure>
