<script lang="ts">
// The places a chat moved on, beside its transcript: each one by where it
// sits in the chat (when it started and how long it is), with the request
// that opened it quoted beneath as what the person typed. A model-written
// name, when the person asked for one, heads its entry. Not a table of
// contents: about half of the places a reader would mark are found, so the
// list says where the conversation moved on rather than outlining it.
import SignpostIcon from "phosphor-svelte/lib/SignpostIcon";
import Icon from "$lib/components/Icon.svelte";
import { type ChatChapters, chapterPlace } from "../lib/chapters";

let {
  chapters,
  current,
  timeZone,
  onchapter,
}: {
  chapters: ChatChapters;
  /** The chapter the reader is in, by its index; -1 when unknown. */
  current: number;
  /** The home time zone chapters' start times are told in. */
  timeZone: string | undefined;
  onchapter: (message: string) => void;
} = $props();
</script>

<div class="chapters">
  <h2 class="cs-h"><span><Icon icon={SignpostIcon} size={14} />Where it moved on</span></h2>
  <ol>
    {#each chapters.chapters as chapter, index (chapter.messageId)}
      <li>
        <button type="button" class:on={current === index} aria-current={current === index ? "location" : undefined} onclick={() => onchapter(chapter.messageId)}>
          {#if chapter.title}<b>{chapter.title}</b>{/if}
          <span class="place">{chapterPlace(chapter, index, chapters.unit, timeZone)}</span>
          {#if chapter.opening}<q>{chapter.opening}</q>{/if}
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
  }
  .cs-h > span {
    display: inline-flex;
    align-items: center;
    gap: 7px;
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
  button {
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
  button:hover {
    background: var(--surface-hover);
    color: var(--text-strong);
  }
  button.on {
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
