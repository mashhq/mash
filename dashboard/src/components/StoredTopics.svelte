<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import { onDestroy, untrack } from "svelte";
import * as Select from "$lib/components/ui/select";
import { isAgent } from "../lib/api";
import type { HistorySelection } from "../lib/insightScope";
import { onChange } from "../lib/live";
import { stableRead } from "../lib/queries";
import { chatHref } from "../lib/route.svelte";
import { readStoredTopics, topicMembers } from "../lib/storedTopics";
import { addDays, dayOf, dayStart, zoneName } from "../lib/zoneDays";
import QueryError from "./QueryError.svelte";
import Themes from "./Themes.svelte";
import TopicMap from "./TopicMap.svelte";

let { timeZone, timeline = false }: { timeZone: string; timeline?: boolean } = $props();
const client = useQueryClient();
const today = untrack(() => dayOf(Date.now(), timeZone));
let since = $state(addDays(today, -29));
let until = $state(today);
let project = $state("");
let source = $state("");
let agent = $state("");
let failure = $state("");
let sequence = $state(0);
let blocked = $state(false);
let historical = $state(false);
let categories = $state(false);
let selected = $state<string | null>(null);
let selection = $state<HistorySelection>(
  untrack(() => ({ start: dayStart(since, timeZone), end: dayStart(addDays(until, 1), timeZone) })),
);
const query = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "stored-topics", selection, sequence],
  enabled: !blocked && !historical && !categories,
  queryFn: ({ signal }: { signal: AbortSignal }) => readStoredTopics(selection, signal),
}));
const result = $derived(blocked ? undefined : query.data);
const roots = $derived(result?.topics.filter((topic) => topic.parent_id === null) ?? []);
const chosen = $derived(result?.topics.find((topic) => topic.id === selected));
const visible = $derived(
  selected && result ? result.topics.filter((topic) => topic.parent_id === selected) : roots,
);
const members = $derived(result && selected ? topicMembers(result, selected) : []);
const chats = $derived([
  ...new Map(
    members.map((member) => [JSON.stringify([member.source_id, member.chat_id]), member]),
  ).values(),
]);
const days = $derived.by(() => {
  const counts = new Map<string, number>();
  for (const member of members) {
    if (member.timestamp !== null) {
      const day = dayOf(member.timestamp, timeZone);
      counts.set(day, (counts.get(day) ?? 0) + 1);
    }
  }
  return [...counts].sort(([a], [b]) => a.localeCompare(b));
});
function read(): void {
  const start = since ? dayStart(since, timeZone) : null;
  const end = until ? dayStart(addDays(until, 1), timeZone) : null;
  if (start !== null && end !== null && start >= end) {
    failure = "Through must be on or after From.";
    return;
  }
  failure = "";
  selection = {
    start,
    end,
    ...(project.trim() ? { projects: [project.trim()] } : {}),
    ...(source ? { sources: [source] } : {}),
    ...(isAgent(agent) ? { agents: [agent] } : {}),
  };
  selected = null;
  blocked = false;
  sequence += 1;
}
onDestroy(
  onChange(() => {
    blocked = true;
    selected = null;
    void client.cancelQueries({ queryKey: ["insights", "stored-topics"] });
    client.removeQueries({ queryKey: ["insights", "stored-topics"] });
  }),
);
onDestroy(() => {
  void client.cancelQueries({ queryKey: ["insights", "stored-topics"] });
});
</script>

<section class="grid min-w-0 gap-6">
  <header class="flex flex-wrap items-start justify-between gap-4">
    <div><h2 class="text-3xl tracking-tight">{timeline ? "Topics over time" : "Themes"}</h2><p class="mt-2 text-sm text-(--text-muted)">Explore one stored hierarchy across your selected dialogue.</p></div>
    <button class="btn" type="button" onclick={() => { historical = !historical; categories = false; }}>{historical ? "Back to stored topics" : "Historical saved analyses"}</button>
    <button class="btn" type="button" onclick={() => { categories = !categories; historical = false; }}>{categories ? "Back to stored topics" : "Use my categories"}</button>
  </header>
  {#if categories}<Themes {timeZone} categoriesOnly />
  {:else if historical}<Themes {timeZone} historical />
  {:else}
    <form class="grid gap-3 sm:grid-cols-2 lg:grid-cols-5" onsubmit={(event) => { event.preventDefault(); read(); }}>
      <label class="grid gap-1 text-sm">From<input class="rounded-(--radius-field) [border:var(--border-strong)] bg-(--surface-field) p-2" type="date" bind:value={since} /></label>
      <label class="grid gap-1 text-sm">Through<input class="rounded-(--radius-field) [border:var(--border-strong)] bg-(--surface-field) p-2" type="date" bind:value={until} /></label>
      <label class="grid gap-1 text-sm">Project<input class="rounded-(--radius-field) [border:var(--border-strong)] bg-(--surface-field) p-2" placeholder="All projects" bind:value={project} /></label>
      <label class="grid gap-1 text-sm">Machine<Select.Root type="single" bind:value={source}><Select.Trigger aria-label="Machine">{result?.sources.find((item) => item.id === source)?.node ?? "All machines"}</Select.Trigger><Select.Content><Select.Item value="" label="All machines" />{#each result?.sources ?? [] as item (item.id)}<Select.Item value={item.id} label={item.node} />{/each}</Select.Content></Select.Root></label>
      <label class="grid gap-1 text-sm">Agent<Select.Root type="single" bind:value={agent}><Select.Trigger aria-label="Agent">{agent || "All agents"}</Select.Trigger><Select.Content><Select.Item value="" label="All agents" />{#each ["claude-code", "codex", "opencode", "copilot", "cursor", "antigravity", "custom"] as item (item)}<Select.Item value={item} label={item} />{/each}</Select.Content></Select.Root></label>
      <button class="btn p self-end" type="submit" disabled={query.isFetching}>Read topics</button>
      <p class="text-xs text-(--text-muted) sm:col-span-2 lg:col-span-5">Dates are days in {zoneName(timeZone)}. Reading uses stored assignments and never rebuilds them.</p>
    </form>
    {#if failure}<p role="alert">{failure}</p>{/if}
    {#if selection.chats?.length}<p>Showing one source-qualified chat. Use Read topics to return to the filter selection.</p>{/if}
    {#if blocked}<p role="status">History changed. Read topics again to see the current selection.</p>{/if}
    <QueryError title="Could not read stored topics" {query} />
    {#if query.isFetching}<p role="status">Reading stored topics…</p>{/if}
    {#if result}
      <div class="grid gap-2 rounded-(--radius-7) bg-(--surface-muted) p-4 text-sm">
        <p>{result.coverage.processed_turns.toLocaleString()} of {result.coverage.selected_turns.toLocaleString()} selected turns processed · {result.coverage.classified_turns.toLocaleString()} classified · {result.coverage.outlier_turns.toLocaleString()} unclassified.</p>
        <p>Hierarchy: {result.freshness}. Generation {result.generation}.</p>
        {#if result.embeddings.state === "unavailable"}<p>{result.embeddings.message}</p>{/if}
        {#each result.warnings as warning (warning)}<p>{warning}</p>{/each}
      </div>
      {#if selected}<div class="flex flex-wrap items-center gap-3"><button class="btn" type="button" onclick={() => selected = chosen?.parent_id ?? null}>Back</button><h3 class="text-lg">{chosen?.title ?? "Selected topic"}</h3><span class="text-sm text-(--text-muted)">{chosen?.chats} chats · {chosen?.turns} turns</span></div>{/if}
      {#if !result.topics.length}<p>No stored topics cover this selection yet.</p>{/if}
      <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
        {#each visible as topic (topic.id)}<button class="grid gap-2 rounded-(--radius-9) [border:var(--border-outline)] bg-(--surface-raised) p-4 text-left" type="button" onclick={() => selected = topic.id}><strong>{topic.title ?? "Unnamed topic"}</strong><span class="text-sm text-(--text-muted)">{topic.chats} chats · {topic.turns} turns</span></button>{/each}
      </div>
      {#if result.topics.length}<TopicMap {result} onSelect={(id) => selected = id} />{/if}
      {#if selected && timeline}<section class="grid gap-2"><h3 class="text-lg">Selected topic by day</h3><table class="text-left text-sm"><thead><tr><th>Day ({zoneName(timeZone)})</th><th>Dialogue turns</th></tr></thead><tbody>{#each days as [day, count] (day)}<tr><td>{day}</td><td>{count}</td></tr>{/each}</tbody></table><p class="text-xs text-(--text-muted)">Each turn is counted once, at its first selected dialogue message. Undated turns are omitted from this table.</p></section>{/if}
      {#if selected}<section class="grid gap-3"><h3 class="text-lg">Chats in this topic</h3>{#each chats as member (JSON.stringify([member.source_id, member.chat_id]))}<div class="flex flex-wrap items-center gap-3"><a class="text-(--text-strong) decoration-(--link-line) underline" href={chatHref(member.chat_id, member.node, member.message_ids[0] ?? "")}>{member.title || "Untitled chat"}</a><button type="button" class="btn sm" onclick={() => { selection = { ...selection, chats: [{ source_id: member.source_id, chat_id: member.chat_id }] }; selected = null; sequence += 1; }}>Only this chat<span class="sr-only">: {member.title}</span></button></div>{/each}</section>{/if}
    {/if}
  {/if}
</section>
