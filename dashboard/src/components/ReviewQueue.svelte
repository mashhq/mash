<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import CaretLeftIcon from "phosphor-svelte/lib/CaretLeftIcon";
import Icon from "$lib/components/Icon.svelte";
import { queueOptions, sections, wording } from "../lib/reviewQueue";
import { serviceAccessOptions } from "../lib/services.svelte";
import QueryError from "./QueryError.svelte";
import ReviewItem from "./ReviewItem.svelte";
import Skeleton from "./Skeleton.svelte";

// The "Needs you" queue: what the reader's agents could not settle alone,
// grouped by why. It reads every machine and changes nothing: each item
// copies a prompt for the reader's agent.
const queue = createQuery(() => queueOptions);
// A memory can be changed only where it was saved, so each prompt names a
// machine other than this one.
const access = createQuery(() => serviceAccessOptions);
const localNode = $derived(access.data?.localNode ?? "");
const grouped = $derived(queue.data ? sections(queue.data.items) : []);
const shown = $derived(queue.data?.items.length ?? 0);
</script>

<div class="rq">
  <header>
    <a class="rq-b" href="#/records?"><Icon icon={CaretLeftIcon} size={14} />Memory</a>
    <h1 class="h1">Needs you</h1>
    <p class="meta">What your agents could not settle alone. Each one copies a prompt for your agent; nothing here changes a memory.</p>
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
            <ReviewItem {item} {localNode} />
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
