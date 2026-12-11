<script lang="ts">
import type { HTMLTextareaAttributes } from "svelte/elements";
import { type Coloured, colouredFor } from "../lib/codeField";
import type { Language } from "../lib/codeLanguage";
import { highlight } from "../lib/highlighter";

// A field for typing code, coloured as it is typed. The textarea does all the
// work, typing, selection, copying, input methods and its shortcuts, and is
// what a screen reader reads; its text is transparent over a coloured copy
// drawn behind it with the same font, padding, wrapping and scroll position.
// The copy shows plain until Shiki has loaded, so nothing moves when colour
// arrives, and the textarea keeps its own height and resize handle.
let {
  value = $bindable(""),
  language,
  id,
  rows = 6,
  placeholder,
  onkeydown,
}: {
  value?: string;
  language: Language;
  id: string;
  rows?: number;
  placeholder?: string;
  onkeydown?: HTMLTextareaAttributes["onkeydown"];
} = $props();

/** Larger text stays plain: colouring it on every key would lag. */
const LIMIT = 20_000;
let coloured = $state<Coloured>();
let copy = $state<HTMLPreElement>();
const lines = $derived(colouredFor(coloured, value));

$effect(() => {
  const source = value;
  if (source.length > LIMIT) return;
  let live = true;
  highlight(source, language).then(
    (tokens) => {
      if (live) coloured = { source, tokens };
    },
    // Without a highlighter the plain text is still right.
    () => {},
  );
  return () => {
    live = false;
  };
});

function follow(event: Event & { currentTarget: HTMLTextAreaElement }): void {
  if (!copy) return;
  copy.scrollTop = event.currentTarget.scrollTop;
  copy.scrollLeft = event.currentTarget.scrollLeft;
}
</script>

<div class="code-field">
  <pre bind:this={copy} aria-hidden="true" data-coloured={lines ? "" : undefined}>{#if lines}{#each lines as line, index (index)}{#each line as token, at (at)}<span style:color={token.color}>{token.content}</span>{/each}{#if index < lines.length - 1}{"\n"}{/if}{/each}{:else}{value}{/if}{"\n"}</pre>
  <textarea {id} bind:value {rows} {placeholder} {onkeydown} spellcheck="false" autocapitalize="off" autocomplete="off" onscroll={follow}></textarea>
</div>

<style>
  .code-field { position: relative; display: grid; border-radius: var(--radius-4); background: var(--surface-well); }
  pre, textarea { margin: 0; padding: 12px; border: var(--border-strong); border-radius: var(--radius-4); font: 12px/1.65 var(--type-mono); letter-spacing: normal; tab-size: 2; white-space: pre-wrap; overflow-wrap: anywhere; word-break: normal; scrollbar-gutter: stable; }
  pre { position: absolute; inset: 0; overflow: hidden; border-color: transparent; color: var(--text-body); pointer-events: none; }
  textarea { position: relative; width: 100%; min-height: 0; resize: vertical; overflow: auto; background: transparent; color: transparent; caret-color: var(--text-strong); }
  textarea::placeholder { color: var(--text-faint); }
</style>
