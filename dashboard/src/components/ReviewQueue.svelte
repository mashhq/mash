<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import CaretLeftIcon from "phosphor-svelte/lib/CaretLeftIcon";
import Icon from "$lib/components/Icon.svelte";
import { type Decide, ReviewRefused, sendReview, settled } from "../lib/review";
import { queueOptions, sections, wording } from "../lib/reviewQueue";
import { serviceAccessOptions } from "../lib/services.svelte";
import QueryError from "./QueryError.svelte";
import ReviewItem from "./ReviewItem.svelte";
import Skeleton from "./Skeleton.svelte";

// The "Needs you" queue: what the reader's agents could not settle alone,
// grouped by why, across every machine. Where this dashboard takes reviews,
// each item's buttons record the reader's decision; everywhere, an item
// copies a prompt for the reader's agent.
const queue = createQuery(() => queueOptions);
const client = useQueryClient();
// A memory's words are changed only where it was saved, so a prompt names a
// machine other than this one.
const access = createQuery(() => serviceAccessOptions);
const localNode = $derived(access.data?.localNode ?? "");
const grouped = $derived(queue.data ? sections(queue.data.items) : []);
const shown = $derived(queue.data?.items.length ?? 0);
/** What the last review did, said once at the top of the page. */
let outcome = $state("");
// A saved review is not drawn until Mash says what the queue now holds: the
// queue, the count beside Memory and every memory are read again.
async function reread(): Promise<void> {
  await Promise.all(
    ["record-queue", "records", "record"].map((key) =>
      client.invalidateQueries({ queryKey: [key] }),
    ),
  );
}
const decide: Decide = async (decision, operation) => {
  outcome = "";
  try {
    await sendReview(decision, operation, queue.data?.revision ?? "");
  } catch (error) {
    // A list that had changed is read again; the reader chooses again.
    if (error instanceof ReviewRefused && error.stale) await reread();
    throw error;
  }
  await reread();
  outcome = settled[decision.action];
};
</script>

<div class="rq">
  <header>
    <a class="rq-b" href="#/records?"><Icon icon={CaretLeftIcon} size={14} />Memory</a>
    <h1 class="h1">Needs you</h1>
    <p class="meta">{#if queue.data && !queue.data.reviewable}What your agents could not settle alone. Each one copies a prompt for your agent; nothing here changes a memory.{:else}What your agents could not settle alone. Your choice is kept beside the memory; its words stay as saved.{/if}</p>
    <p class="rq-o" role="status">{outcome}</p>
  </header>
  {#if queue.isPending}<Skeleton rows={4} />{/if}
  <QueryError title="Couldn’t load what needs you" query={queue} />
  {#if queue.data && !queue.error}
    {#if !queue.data.total}
      <p class="rq-none">Memory needs nothing from you.</p>
    {:else}
      {#each grouped as section (section.reason)}
        <section class="rq-s" aria-labelledby="rq-{section.reason}">
          <h2 id="rq-{section.reason}">{wording[section.reason].title}<span class="rq-n">{section.items.length}</span></h2>
          <p class="rq-a">{wording[section.reason].about}</p>
          {#each section.items as item (JSON.stringify(item.records.map(({ record }) => [record.node, record.id])))}
            <ReviewItem {item} {localNode} decide={queue.data.reviewable ? decide : undefined} />
          {/each}
        </section>
      {/each}
      {#if queue.data.total > shown}<p class="meta">Showing the first {shown} of {queue.data.total.toLocaleString()}. The rest appear as these are settled.</p>{/if}
    {/if}
  {/if}
</div>

<style>
  .rq {
    display: flex;
    flex-direction: column;
    gap: 24px;
  }
  header {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .rq-b {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    align-self: flex-start;
    font-size: 13px;
    color: var(--text-muted);
  }
  .rq-b:hover {
    color: var(--text-strong);
  }
  .rq-o {
    font-size: 13px;
    color: var(--status-ok-text);
  }
  .rq-o:empty {
    display: none;
  }
  .rq-none {
    font-size: 14px;
    color: var(--text-muted);
  }
  .rq-s {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  h2 {
    display: flex;
    align-items: baseline;
    gap: 8px;
    font-size: 16px;
    font-weight: var(--weight-strong);
    color: var(--text-strong);
  }
  .rq-n {
    font-size: 12.5px;
    font-weight: var(--weight-regular);
    color: var(--text-faint);
  }
  .rq-a {
    max-width: 62ch;
    margin-top: -6px;
    font-size: 13px;
    line-height: 1.5;
    color: var(--text-muted);
  }
</style>
