<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import { stableRead } from "../lib/queries";
import { savedQuestions } from "../lib/reportDocuments";
import QueryError from "./QueryError.svelte";

// The questions the person saved: methods, never answers. Each runs again
// over history as it is when asked in those words; removing one forgets
// only the method. `onadd` puts one in the report being edited.
let { onadd = undefined }: { onadd?: ((question: string) => void) | undefined } = $props();
const client = useQueryClient();
const key = ["insights", "saved-questions"];
const listed = createQuery(() => ({
  ...stableRead,
  queryKey: key,
  queryFn: ({ signal }: { signal: AbortSignal }) => savedQuestions(signal),
}));
let removing = $state("");

async function remove(id: string): Promise<void> {
  removing = id;
  try {
    client.setQueryData(key, await savedQuestions(new AbortController().signal, id));
  } finally {
    removing = "";
  }
}
</script>

<section class="saved" aria-labelledby="saved-questions-heading">
  <h3 id="saved-questions-heading">Saved questions</h3>
  <QueryError title="Could not list saved questions" query={listed} />
  {#if listed.data && !listed.data.questions.length}
    <p>None yet. After you ask the same question again, an answer offers to save it; only the way it was answered is kept.</p>
  {/if}
  <ul>
    {#each listed.data?.questions ?? [] as saved (saved.id)}
      <li>
        <span>{saved.phrasings[0]}<small>{saved.interpretation} · saved {saved.saved_at.slice(0, 10)}{saved.phrasings.length > 1 ? ` · ${saved.phrasings.length} phrasings` : ""}</small></span>
        <div class="controls">
          {#if onadd}<button type="button" class="btn" onclick={() => onadd?.(saved.phrasings[0] ?? "")}>Add to report</button>{/if}
          <button type="button" class="btn" disabled={removing === saved.id} aria-label={`Remove saved question ${saved.phrasings[0]}`} onclick={() => void remove(saved.id)}>Remove</button>
        </div>
      </li>
    {/each}
  </ul>
</section>

<style>
  .saved { display: grid; gap: 8px; }
  h3 { margin: 0; color: var(--text-strong); font-size: 13px; }
  p, small { margin: 0; color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; }
  li { display: grid; gap: 6px; padding-bottom: 8px; border-bottom: var(--border-divider); }
  span { display: grid; gap: 2px; font-size: 13px; color: var(--text-body); overflow-wrap: anywhere; }
  .controls { display: flex; gap: 6px; }
</style>
