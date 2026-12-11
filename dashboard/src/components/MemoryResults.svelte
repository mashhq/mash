<script lang="ts">
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import BrainIcon from "phosphor-svelte/lib/BrainIcon";
import CircleDashedIcon from "phosphor-svelte/lib/CircleDashedIcon";
import FileDashedIcon from "phosphor-svelte/lib/FileDashedIcon";
import GitDiffIcon from "phosphor-svelte/lib/GitDiffIcon";
import Icon from "$lib/components/Icon.svelte";
import { plainTitle } from "../lib/markdown";
import { current, shownQuote, why } from "../lib/memorySearch";
import {
  label,
  type NativeRecord,
  scopeLabel,
  scopeName,
  standing,
  statePill,
} from "../lib/records";
import { chatHref, recordHref } from "../lib/route.svelte";
import { standingTone } from "../lib/tone";
import type { ChatSummary } from "../lib/types";
import ChatPlace from "./ChatPlace.svelte";
import Highlight from "./Highlight.svelte";
import KindPill from "./KindPill.svelte";

// "From memory" on the search page: the saved memories a search found, as
// results of their own above the chats and never mixed in among them. Each
// says what was saved, the words it rests on with the chat, agent and machine
// they came from, and why it was found. Nothing found draws nothing.
let {
  records,
  chats,
  query,
  memoryHref,
  limit = 3,
}: {
  /** What the search found, best match first. */
  records: readonly NativeRecord[];
  /** Every chat in view, to name the one a memory quotes. */
  chats: readonly ChatSummary[];
  query: string;
  /** The memory page with the same search, where a memory's page returns to. */
  memoryHref: string;
  limit?: number;
} = $props();
const shown = $derived(records.slice(0, limit));
</script>

{#if shown.length}
  <section class="mr" aria-label="From memory">
    <h2 class="sx-label"><a href={memoryHref}>From memory</a></h2>
    {#each shown as record (record.node + record.id)}
      {@const revision = current(record)}
      {#if revision}
        {@const matched = record.matched ?? []}
        {@const source = shownQuote(revision, matched, query)}
        {@const chat = source ? chats.find((chat) => chat.id === source.chatId && chat.machine === record.node) : undefined}
        {@const settled = standing(revision)}
        {@const reason = why(matched)}
        <article class="mr-r">
          <span class="mr-i" aria-hidden="true"><Icon icon={BrainIcon} size={13} /></span>
          <div class="mr-t">
            <a class="mr-s" href={recordHref(record.id, record.node, memoryHref)}><Highlight text={revision.statement} {query} /></a>
            <p class="mr-m">
              <KindPill kind={revision.details.kind} lower />
              {#if statePill(revision.details.state) === "bad"}<span class="pill bad">{label(revision.details.state).toLowerCase()}</span>{/if}
              {#if settled !== "established"}<span class="pill st tone-{standingTone(settled)}"><Icon icon={CircleDashedIcon} size={12} />{settled}</span>{/if}
              {#if record.conflicted}<span class="pill bad"><Icon icon={GitDiffIcon} size={12} />may conflict</span>{/if}
              {#if !revision.evidenceCurrent}<span class="pill bad"><Icon icon={FileDashedIcon} size={12} />source changed</span>{/if}
              <span title={scopeLabel(record.scope)}>{scopeName(record.scope)}</span>
              <ChatPlace agent={chat?.agent} machine={record.node} />
            </p>
            {#if source}
              <blockquote class="mr-q"><Highlight text={source.quote} {query} /></blockquote>
              <p class="mr-f">
                {#if chat}<span class="mr-c">{plainTitle(chat.title)}</span>{/if}
                <a class="a" href={chatHref(source.chatId, record.node, source.messageId)}><Icon icon={ArrowSquareOutIcon} size={12} />Open the message</a>
              </p>
            {/if}
            {#if reason}<p class="mr-w">{reason}</p>{/if}
          </div>
        </article>
      {/if}
    {/each}
    {#if records.length > shown.length}<p class="mr-more"><a class="a" href={memoryHref}>More in Memory</a></p>{/if}
  </section>
{/if}

<style>
  .mr {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-bottom: 8px;
  }
  .mr-r {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    padding: 12px 14px;
    border-radius: var(--radius-7);
    background: var(--surface-raised);
    box-shadow:
      0 0 0 var(--stroke-outline) var(--memory-ring),
      var(--memory-glow);
    color: var(--text-strong);
  }
  .mr-i {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 26px;
    border-radius: var(--radius-5);
    background: var(--memory-tile);
    color: var(--memory-tile-text);
  }
  .mr-t {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .mr-s {
    font-size: 13.5px;
    font-weight: var(--weight-strong);
    line-height: 1.4;
    color: var(--text-strong);
    overflow-wrap: anywhere;
  }
  .mr-m,
  .mr-f {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 8px;
    font-size: 12px;
    color: var(--text-faint);
  }
  .mr-q {
    margin: 0;
    padding-left: 10px;
    border-left: 2px solid var(--memory-ring);
    font-size: 13px;
    line-height: 1.55;
    color: var(--text-muted);
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    overflow: hidden;
  }
  .mr-c {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-muted);
  }
  .mr-f .a {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .mr-w,
  .mr-more {
    font-size: 12px;
    color: var(--text-faint);
  }
  .mr-more {
    padding: 0 8px;
  }
  .mr :global(mark) {
    box-shadow: var(--find-glow);
    color: inherit;
  }
</style>
