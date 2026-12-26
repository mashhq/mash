<script lang="ts">
import { mashy } from "../lib/mashy.svelte";

function toggle(): void {
  const narrow = matchMedia("(max-width: 700px), (max-height: 500px)").matches;
  const entry = (history.state as { mashy?: boolean } | null)?.mashy === true;
  if (mashy.open && entry) {
    history.back();
    return;
  }
  if (!mashy.open && narrow && !entry) history.pushState({ mashy: true }, "");
  mashy.toggle();
}
</script>

<button id="mashy-toggle" type="button" aria-label="Mashy" aria-controls="mashy" aria-expanded={mashy.open} aria-describedby={mashy.unread ? "mashy-unread" : undefined} class:active={mashy.open} onclick={toggle}>
  <span class="glyph" aria-hidden="true"></span>
  {#if mashy.unread}<span id="mashy-unread" class="sr-only">New answer</span>{/if}
</button>

<style>
  button { position: relative; display: grid; place-items: center; width: 40px; height: 40px; border-radius: var(--radius-control); color: var(--text-muted); }
  button:hover { background: var(--bg-selected); }
  button.active { background: var(--brand-red); color: var(--on-red); }
  .glyph { width: 20px; height: 20px; background: currentColor; mask: url("../assets/mash/icons/sparkle.svg") center / contain no-repeat; }
</style>
