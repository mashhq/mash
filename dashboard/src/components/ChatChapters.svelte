<script lang="ts">
// The places a chat moved on, beside its transcript: each one by where it
// sits in the chat (when it started and how long it is), with the request
// that opened it quoted beneath as what the person typed. Not a table of
// contents: about half of the places a reader would mark are found, so the
// list says where the conversation moved on rather than outlining it. When
// Mashy is set up the reader may press Summarize: Mashy then writes a
// summary, shown above the list, and a name and one line for each chapter,
// which head its entry with its place beneath. Nothing is named without
// that press.
import SignpostIcon from "phosphor-svelte/lib/SignpostIcon";
import SparkleIcon from "phosphor-svelte/lib/SparkleIcon";
import WarningIcon from "phosphor-svelte/lib/WarningIcon";
import Icon from "$lib/components/Icon.svelte";
import { type ChatChapters, chapterPlace, type Summarizing, unsummarized } from "../lib/chapters";
import MoreDetails from "./MoreDetails.svelte";

let {
  chapters,
  current,
  timeZone,
  summarizing,
  onsummarize,
  onchapter,
}: {
  chapters: ChatChapters;
  /** The chapter the reader is in, by its index; -1 when unknown. */
  current: number;
  /** The home time zone chapters' start times are told in. */
  timeZone: string | undefined;
  /** How pressing Summarize stands; absent without Mashy, which hides it. */
  summarizing?: Summarizing | undefined;
  onsummarize?: () => void;
  onchapter: (message: string) => void;
} = $props();
const offered = $derived(
  summarizing !== undefined && summarizing.state !== "busy" && unsummarized(chapters),
);
</script>

<div class="chapters">
  <h2 class="cs-h"><span><Icon icon={SignpostIcon} size={14} />Where it moved on</span>{#if offered}<button class="btn sm" type="button" onclick={onsummarize}><Icon icon={SparkleIcon} size={13} />Summarize</button>{/if}</h2>
  {#if summarizing?.state === "busy"}
    <p class="note" role="status"><span class="spark"><Icon icon={SparkleIcon} size={13} /></span>Mashy is summarizing this chat…</p>
  {:else if summarizing?.state === "failed"}
    <p class="note" role="alert"><Icon icon={WarningIcon} size={13} state="strong" />{summarizing.message}</p>
  {/if}
  {#if chapters.summary}
    <div class="summary"><MoreDetails label="Summary by Mashy" open><p>{chapters.summary}</p></MoreDetails></div>
  {/if}
  <ol>
    {#each chapters.chapters as chapter, index (chapter.messageId)}
      <li>
        <button type="button" class:on={current === index} aria-current={current === index ? "location" : undefined} onclick={() => onchapter(chapter.messageId)}>
          {#if chapter.title}<b>{chapter.title}</b>{/if}
          <span class="place">{chapterPlace(chapter, index, chapters.unit, timeZone)}</span>
          {#if chapter.description}<span class="desc">{chapter.description}</span>{:else if chapter.opening}<q>{chapter.opening}</q>{/if}
        </button>
      </li>
    {/each}
  </ol>
</div>

<style>
  .chapters {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .cs-h {
    display: flex;
    align-items: center;
    min-height: 32px;
    margin-top: 14px;
    padding: 6px 8px 4px;
    font-size: 12px;
    font-weight: var(--weight-label);
    color: var(--text-faint);
    justify-content: space-between;
    gap: 8px;
  }
  .cs-h > span {
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    gap: 7px;
  }
  .note {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    margin: 0;
    padding: 0 8px;
    font-size: 12px;
    line-height: 1.45;
    color: var(--text-muted);
  }
  .spark {
    display: inline-flex;
    animation: breathe 2.4s ease-in-out infinite;
  }
  @keyframes breathe {
    50% {
      opacity: 0.35;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spark {
      animation: none;
    }
  }
  .summary {
    padding: 0 8px;
  }
  .summary p {
    font-size: 12.5px;
    line-height: 1.55;
  }
  .desc {
    font-size: 12px;
    line-height: 1.45;
    color: var(--text-faint);
  }
  ol {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 44vh;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
    scrollbar-width: thin;
    scrollbar-color: var(--line-outline) transparent;
  }
  ol button {
    display: flex;
    flex-direction: column;
    gap: 3px;
    width: 100%;
    padding: 7px 10px;
    border: var(--stroke-strong) solid transparent;
    border-radius: var(--radius-7);
    text-align: left;
    color: var(--text-body);
  }
  ol button:hover {
    background: var(--surface-hover);
    color: var(--text-strong);
  }
  ol button.on {
    border-color: var(--line-strong);
    background: var(--surface-muted);
    color: var(--text-strong);
  }
  b {
    font-size: 12.5px;
    font-weight: var(--weight-strong);
    line-height: 1.4;
  }
  .place {
    font: 11.5px var(--type-mono);
    color: var(--text-muted);
  }
  q {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
    font-size: 12px;
    font-style: italic;
    line-height: 1.45;
    color: var(--text-faint);
  }
</style>
