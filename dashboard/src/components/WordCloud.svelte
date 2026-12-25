<script lang="ts">
// A word cloud drawn as SVG: words packed in the box, sized by weight. When
// they cannot all be packed, the cloud says so and lists every word instead,
// heaviest first, so none is silently left out.
import {
  type CloudList,
  type CloudWord,
  listWords,
  type PlacedWord,
  placeWords,
} from "../lib/wordcloud";

let {
  words,
  title,
  height = 280,
  color = "var(--chart-1)",
  onselect,
}: {
  words: readonly CloudWord[];
  title: string;
  height?: number;
  /** The colour of words without one of their own. */
  color?: string | undefined;
  /** Report a chosen word's row; also lists every word and weight to choose from. */
  onselect?: (row: number) => void;
} = $props();

let width = $state(0);
let host = $state<HTMLElement>();
let drawn = $state.raw<{
  width: number;
  height: number;
  placed: readonly PlacedWord[] | null;
  list: CloudList | null;
} | null>(null);

$effect(() => {
  const target = host;
  const shown = words;
  const across = width;
  const tall = height;
  if (!target || !across || !shown.length) {
    drawn = null;
    return;
  }
  let disposed = false;
  async function draw(target: HTMLElement): Promise<void> {
    const family = getComputedStyle(target).getPropertyValue("--type-sans").trim() || "sans-serif";
    // Words are measured on a canvas, which must use the face the SVG text is drawn in.
    await document.fonts.ready;
    await document.fonts.load(`500 12px ${family}`).catch(() => []);
    if (disposed) return;
    const canvas = () => document.createElement("canvas");
    const placed = placeWords(shown, across, tall, family, canvas);
    const context = placed ? null : canvas().getContext("2d");
    const list = placed
      ? null
      : listWords(shown, across, (text, size) => {
          if (!context) return text.length * size * 0.6;
          context.font = `500 ${size}px ${family}`;
          return context.measureText(text).width;
        });
    drawn = { width: across, height: list?.height ?? tall, placed, list };
  }
  // Width bindings run in ResizeObserver. Draw on the next frame to avoid
  // feeding SVG layout changes back into that observer's current delivery.
  const frame = requestAnimationFrame(() => void draw(target));
  return () => {
    disposed = true;
    cancelAnimationFrame(frame);
  };
});

function fill(word: CloudWord): string {
  return word.color ?? color ?? "var(--chart-1)";
}
// Literal colours are written as attributes, so an exported copy keeps them;
// theme colours are variables, which only a style can name.
function literal(value: string): boolean {
  return !value.startsWith("var(");
}
</script>

{#snippet word(entry: PlacedWord, baseline: "alphabetic" | "middle")}
  {@const colour = fill(entry)}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions (every word is also a button under Inspect chart values) -->
  <text role="graphics-symbol" aria-label={`${entry.text}, association ${entry.weight}`} x={entry.x} y={entry.y} font-size={entry.size} text-anchor="middle" dominant-baseline={baseline} fill={literal(colour) ? colour : undefined} style:fill={literal(colour) ? undefined : colour} class:selectable={onselect} onclick={() => onselect?.(entry.row)}>{entry.shown}</text>
{/snippet}

<figure aria-label={title} bind:clientWidth={width} bind:this={host}>
  {#if !words.length}<div class="empty">Run this analysis again to draw its chart.</div>
  {:else if drawn}
    <svg width={drawn.width} height={drawn.height} viewBox={`0 0 ${drawn.width} ${drawn.height}`} role="img" aria-label={title}>
      {#if drawn.placed}
        <g class="cloud_words">{#each drawn.placed as entry (entry.row)}{@render word(entry, "alphabetic")}{/each}</g>
      {:else if drawn.list}
        <text class="cloud_notice" x={drawn.width / 2} y="8" text-anchor="middle" dominant-baseline="hanging" style:fill={color}>{#each drawn.list.notice as line, index (index)}<tspan x={drawn.width / 2} dy={index ? 15 : 0}>{line}</tspan>{/each}</text>
        <g class="fallback_words">{#each drawn.list.words as entry (entry.row)}{@render word(entry, "middle")}{/each}</g>
      {/if}
    </svg>
  {/if}
  {#if onselect && words.length}
    <details><summary>Inspect chart values</summary><div class="values">
      {#each words as entry (entry.row)}
        <button type="button" aria-label={`${entry.text}, ${entry.weight}`} onclick={() => onselect?.(entry.row)}>{entry.text}<strong>{entry.weight.toLocaleString()}</strong></button>
      {/each}
    </div></details>
  {/if}
</figure>

<style>
  figure { margin: 0; min-width: 0; overflow: hidden; }
  svg { display: block; max-width: 100%; font-family: var(--type-sans); font-weight: var(--weight-regular); }
  .cloud_notice { font-size: 11px; font-weight: 400; }
  .selectable { cursor: pointer; }
  details { margin-top: 16px; font-size: 12px; color: var(--text-muted); }
  summary { cursor: pointer; }
  .values { display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 4px; max-height: 240px; overflow: auto; margin-top: 8px; }
  .values button { display: flex; justify-content: space-between; gap: 12px; text-align: left; padding: 8px; border: var(--border-outline); border-radius: var(--radius-3); background: var(--surface-raised); color: var(--text-body); }
  .values button:hover { background: var(--surface-hover); }
  .empty { display: grid; place-items: center; min-height: 230px; color: var(--text-muted); }
</style>
