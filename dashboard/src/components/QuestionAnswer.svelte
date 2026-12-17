<script lang="ts">
import type { QuestionAnswer } from "../lib/reportDocuments";
import { chatHref } from "../lib/route.svelte";

let { answer }: { answer: QuestionAnswer } = $props();
const sources = $derived([
  ...new Set(answer.parts.flatMap((part) => part.citations.map((citation) => citation.handle))),
]);
</script>

<div class="grid min-w-0 gap-3">
  {#each answer.parts as part, index (index)}
    <p class="text-sm leading-relaxed wrap-anywhere text-[var(--text-body)]">
      {part.text}
      {#each part.citations as citation, at (at)}
        {#if citation.chat_id}
          <a class="ml-1 align-super text-xs text-[var(--text-muted)]" href={chatHref(citation.chat_id, citation.node ?? "", citation.message_id ?? "")} aria-label={`Source ${sources.indexOf(citation.handle) + 1}`} title="Open supporting history">{sources.indexOf(citation.handle) + 1}</a>
        {:else}
          <span class="ml-1 align-super text-xs text-[var(--text-muted)]" title="Measured evidence shown below">{sources.indexOf(citation.handle) + 1}</span>
        {/if}
      {/each}
    </p>
  {/each}
  {#each answer.limitations as limitation, index (index)}
    <p class="text-xs leading-relaxed text-[var(--text-muted)]">{limitation}</p>
  {/each}
  <details class="text-xs text-[var(--text-muted)]">
    <summary class="cursor-pointer">Evidence and usage</summary>
    <div class="mt-2 grid gap-3">
      {#each answer.lookups as lookup (lookup.handle)}
        <section class="grid min-w-0 gap-1" aria-label={lookup.handle}>
          <p>{lookup.handle} · {lookup.result.kind}</p>
          {#if lookup.result.kind === "evidence"}
            <p>{lookup.result.data.items.length} excerpts · {lookup.result.data.figures.length} measurements{lookup.result.data.truncated ? " · bounded sample" : ""}</p>
            {#each lookup.result.data.figures as figure (figure.handle)}
              <p>{figure.handle}: {figure.label} · {figure.value.toLocaleString()} {figure.unit}</p>
            {/each}
            {#each lookup.result.data.coverage as coverage (coverage.field)}
              <p>{coverage.field}: {coverage.current} current, {coverage.stale} stale, {coverage.missing} missing</p>
            {/each}
          {:else if lookup.result.kind === "dialogue"}
            <p>{lookup.result.data.messages.length} messages{lookup.result.data.truncated ? " · incomplete or clipped" : ""}</p>
          {:else}
            <code class="block whitespace-pre-wrap break-words">{lookup.result.data.provenance.sql}</code>
            <div class="overflow-x-auto">
              <table class="text-left">
                <thead><tr>{#each lookup.result.data.columns as column (column.name)}<th class="pr-3">{column.name}</th>{/each}</tr></thead>
                <tbody>{#each lookup.result.data.rows as row, at (at)}<tr>{#each row as cell, column (column)}<td class="pr-3">{cell == null ? "—" : String(cell)}</td>{/each}</tr>{/each}</tbody>
              </table>
            </div>
            {#if lookup.result.data.truncated}<p>More rows exist than shown.</p>{/if}
          {/if}
        </section>
      {/each}
      <p>{answer.spend.requests} model requests{answer.spend.cost_usd == null ? "" : ` · US$${answer.spend.cost_usd.toFixed(4)}`} · {(answer.elapsed_ms / 1000).toFixed(1)} seconds</p>
    </div>
  </details>
</div>
