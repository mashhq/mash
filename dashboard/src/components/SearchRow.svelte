<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import SignpostIcon from "phosphor-svelte/lib/SignpostIcon";
import Icon from "$lib/components/Icon.svelte";
import { whenLabel } from "../lib/browse";
import { matchedChapterLabel } from "../lib/chapters";
import { chatMenu } from "../lib/chatMenu";
import { contextMenu } from "../lib/contextMenu.svelte";
import { plainTitle } from "../lib/markdown";
import { current } from "../lib/memorySearch";
import { onThisMachine } from "../lib/openIn";
import { catalogOptions } from "../lib/queries";
import { kindIcons } from "../lib/recordIcons";
import { kindWithArticle, type NativeRecord } from "../lib/records";
import { recordHref, recordsHref } from "../lib/route.svelte";
import { recency } from "../lib/tone";
import type { ChatSummary, MatchedChapter } from "../lib/types";
import AgentMark from "./AgentMark.svelte";
import ChatPlace from "./ChatPlace.svelte";
import DecisionCount from "./DecisionCount.svelte";
import Highlight from "./Highlight.svelte";
import SubagentPill from "./SubagentPill.svelte";

// One chat in the search page's list: its agent and title with its age, the
// passage that matched with the searched words marked, then where it ran.
// The row the preview shows is the current one. A chat that memories were
// saved from says so under the row, each a link to its memory. When Mash
// still held the chat's chapters, a quiet line says which one the passage is
// in: by its start in the home time zone, or by the name Mashy wrote.
// Search never finds chapters, so most rows have none.
let {
  chat,
  href,
  query = "",
  snippet = "",
  chapter,
  timeZone,
  decisions = 0,
  saved = [],
  parentTitle,
  selected = false,
  onselect,
}: {
  chat: ChatSummary;
  href: string;
  query?: string;
  snippet?: string;
  /** The chapter the passage is in, when Mash had the chat's chapters. */
  chapter?: MatchedChapter | undefined;
  /** The home time zone a chapter's start is told in. */
  timeZone?: string | undefined;
  decisions?: number;
  /** The memories in force that were saved from this chat. */
  saved?: readonly NativeRecord[];
  parentTitle?: string | undefined;
  selected?: boolean;
  /** The reader moved to this row, with the pointer or the keyboard. */
  onselect?: () => void;
} = $props();
const now = Date.now();
const savedShown = 2;
// A memory's page returns to the memories saved from this chat.
const memoryHref = $derived(recordsHref(new URLSearchParams({ chat: chat.id })));
// A right-click offers the chat's own menu (lib/chatMenu.ts).
const catalogue = createQuery(() => catalogOptions);
function menu(event: MouseEvent, chat: ChatSummary, href: string): void {
  const local = onThisMachine(chat, catalogue.data?.localNode);
  contextMenu.show(event, chatMenu(chat, href, local));
}
</script>

<div class="sr-w">
<a class="sr chatrow" class:on={selected} {href} oncontextmenu={(event) => menu(event, chat, href)} aria-current={selected ? "true" : undefined} data-row onmouseenter={onselect} onfocus={onselect}>
  <span class="sr-t">
    <AgentMark agent={chat.agent} size="sm" />
    <b><Highlight text={plainTitle(chat.title)} {query} /></b>
    <SubagentPill {chat} {parentTitle} />
    {#if decisions}<span class="pill decision"><DecisionCount count={decisions} /></span>{/if}
    <span class="sr-when {recency(chat.updatedMs, now)}">{whenLabel(chat.updatedMs, now)}</span>
  </span>
  {#if snippet}<span class="sr-s"><Highlight text={plainTitle(snippet)} {query} /></span>{/if}
  {#if chapter}<span class="sr-c"><Icon icon={SignpostIcon} size={12} /><span>{matchedChapterLabel(chapter, timeZone)}</span></span>{/if}
  <span class="sr-m"><ChatPlace agent={chat.agent} machine={chat.machine} project={chat.project ?? ""} led /></span>
</a>
{#if saved.length}
  <p class="sr-saved">
    {#each saved.slice(0, savedShown) as record (record.node + record.id)}
      {@const revision = current(record)}
      {#if revision}<a class="pill kind-{revision.details.kind}" href={recordHref(record.id, record.node, memoryHref)} title={revision.statement}><Icon icon={kindIcons[revision.details.kind]} size={12} />Saved as {kindWithArticle(revision.details.kind)}</a>{/if}
    {/each}
    {#if saved.length > savedShown}<a class="a" href={memoryHref}>and {saved.length - savedShown} more</a>{/if}
  </p>
{/if}
</div>

<style>
  .sr-w {
    display: flex;
    flex-direction: column;
  }
  .sr-saved {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 8px;
    padding: 0 14px 10px 44px;
    font-size: 12px;
  }
  .sr {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 12px 14px;
    border: 0;
    border-radius: var(--radius-7);
    color: var(--text-strong);
    text-decoration: none;
  }
  .sr:hover {
    background: var(--surface-hover);
    color: var(--text-strong);
  }
  .sr.on {
    background: var(--selected-surface);
  }
  .sr-t {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .sr-t > b {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13.5px;
    font-weight: var(--weight-strong);
  }
  .sr-t > :global(.pill) {
    flex: none;
  }
  .sr-when {
    flex: none;
    margin-left: auto;
    padding-left: 8px;
    font-size: 12px;
    color: var(--text-faint);
  }
  .sr-s,
  .sr-c,
  .sr-m {
    padding-left: 30px;
  }
  .sr-c {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    font-size: 12px;
    color: var(--text-faint);
  }
  .sr-c > span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sr-s {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    overflow: hidden;
    font-size: 13px;
    line-height: 1.55;
    color: var(--text-muted);
    overflow-wrap: anywhere;
  }
  .sr :global(mark) {
    box-shadow: var(--find-glow);
    color: var(--text-strong);
  }
  .sr-m {
    font-size: 12px;
    color: var(--text-faint);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
