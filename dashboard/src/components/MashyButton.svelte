<script lang="ts">
// Mashy's circle, floating in the screen's bottom right corner like a help
// widget, so it is hard to overlook. Mashy.svelte draws the window it opens.
// The stylesheet keeps the circle off what the page shows: pages end with
// room to scroll clear of it, and on a phone it tucks to the edge while the
// reader scrolls down, or while it rests over much of a control the reader
// could press. A wider screen keeps it in place, where the reader expects to
// find it, and chats keep a lane for it.
import { asset } from "../lib/asset";
import { mashy } from "../lib/mashy.svelte";
import { watchCovering, watchScrolling } from "../lib/tuck";

interface Props {
  /** Open Mashy, or close it. */
  readonly ontoggle: () => void;
}
const { ontoggle }: Props = $props();

let circle = $state<HTMLButtonElement>();
$effect(() => watchScrolling());
$effect(() => (circle ? watchCovering(circle) : undefined));
</script>

<button bind:this={circle} id="mashy-fab" type="button" aria-label={mashy.open ? "Close Mashy" : "Open Mashy"} aria-expanded={mashy.open} onclick={ontoggle}>
  <img src={asset("mashy.png")} alt="" />
  {#if mashy.unread}<span class="dot"></span><span class="sr-only">New answer</span>{/if}
</button>

<style>
  /* On a phone, resting over a control, the circle tucks as it does while the
     reader scrolls down (terminal.css), unless Mashy is open, new messages
     are offered or the circle has keyboard focus. */
  @media (max-width: 800px) {
    :global(:root[data-covering]:not(:has(#mashy, .newpill .btn))) button:not(:focus-visible) {
      translate: var(--tuck-shift, 58px) 0;
      scale: var(--tuck-scale, 0.8);
      opacity: var(--tuck-fade, 0.6);
      pointer-events: none;
    }
  }
</style>
