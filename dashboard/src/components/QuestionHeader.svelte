<script lang="ts">
import type { QuestionAnswer } from "../lib/reportDocuments";

// The one header an answer carries on every surface: how the question was
// read, the saved question it ran, how each piece was made (proxies
// marked), what no step could express, what the notes cover, what the
// model work was estimated to take and what it cost. Quiet lines; nothing
// to press.
let { header }: { header: QuestionAnswer["header"] } = $props();
</script>

<header class="qh" aria-label="How this was answered">
  <p class="read">{header.state === "clarify" ? "Which did you mean?" : header.state === "unanswerable" ? "Mash cannot answer this from your history." : `Read as: ${header.interpretation}`}</p>
  {#if header.saved}<p>Matched your saved question “{header.saved.phrasing}”</p>{/if}
  {#each header.pieces as piece (piece.rung + piece.label)}<p>{piece.label}{#if piece.proxy}{" · a proxy"}{/if}</p>{/each}
  {#each header.not_modelled as gap (gap)}<p>Not modelled: {gap}</p>{/each}
  {#if header.coverage}<p>{header.coverage}</p>{/if}
  {#if header.estimate}<p>{header.estimate}</p>{/if}
  {#if header.cost}<p>{header.cost}</p>{/if}
</header>

<style>
  .qh { display: grid; gap: 3px; }
  p { margin: 0; color: var(--text-muted); font-size: 12px; line-height: 1.5; overflow-wrap: anywhere; }
  .read { color: var(--text-body); font-size: 13px; }
</style>
