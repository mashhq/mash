<script lang="ts">
import type { FieldCoverage } from "../lib/coverage";
import CoverageNote from "./CoverageNote.svelte";

// How a report section was made, in one quiet line: counted from the
// period's chats, clustered from them, or a model's reading of the chats it
// cites (or, citing none, written by a model). Coverage of the derived
// fields it reads follows when incomplete.
let {
  method,
  chats,
  coverage = undefined,
}: {
  method: "counted" | "clustered" | "written";
  chats: number;
  coverage?: readonly FieldCoverage[] | undefined;
} = $props();
const count = $derived(`${chats.toLocaleString()} ${chats === 1 ? "chat" : "chats"}`);
const line = $derived(
  method === "counted"
    ? `Counted from ${count}`
    : method === "clustered"
      ? `Clustered from ${count}`
      : chats === 0
        ? "Written by a model"
        : `A model’s reading of ${count}`,
);
</script>

<footer class="method"><p>{line}</p><CoverageNote {coverage} /></footer>

<style>
  .method { display: grid; gap: 4px; }
  p { margin: 0; color: var(--text-faint); font-size: 12px; line-height: 1.5; }
</style>
