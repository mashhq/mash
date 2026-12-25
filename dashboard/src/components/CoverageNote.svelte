<script lang="ts">
import { coverageNote, type FieldCoverage } from "../lib/coverage";

// One quiet line when some of a result's chats lack a derived field it
// reads; what each field lacks behind it. Nothing when every chat has them.
let { coverage }: { coverage: readonly FieldCoverage[] | undefined } = $props();
const note = $derived(coverageNote(coverage));
</script>

{#if note}
  <details class="coverage">
    <summary>{note.line}</summary>
    <ul>{#each note.details as detail (detail)}<li>{detail}</li>{/each}</ul>
    {#if note.derived}<p>Ragabond derives these for each chat as it is written and catches up older chats in the background.</p>{/if}
  </details>
{/if}

<style>
  .coverage { color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  summary { cursor: pointer; width: fit-content; }
  ul { margin: 6px 0 0; padding-left: 18px; }
  p { margin: 6px 0 0; }
</style>
