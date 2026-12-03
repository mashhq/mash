<script lang="ts">
import type { InsightResult, Scalar } from "../lib/insights";
import { chatHref } from "../lib/route.svelte";

let {
  result,
  onselect,
  shared = false,
}: { result: InsightResult; onselect?: (row: number) => void; shared?: boolean } = $props();
let sort = $state<{ column: number; descending: boolean } | null>(null);
const columns = $derived(result.columns.map((column) => column.name));
const rows = $derived.by(() => {
  const rows = result.rows.map((cells, index) => ({ cells, index }));
  if (!sort) return rows;
  const { column, descending } = sort;
  return rows.sort((a, b) => {
    const av = a.cells[column];
    const bv = b.cells[column];
    const order =
      typeof av === "number" && typeof bv === "number"
        ? av - bv
        : String(av ?? "").localeCompare(String(bv ?? ""));
    return descending ? -order : order;
  });
});
const format = (value: Scalar | undefined) =>
  value === null || value === undefined ? "Unknown" : String(value);
function href(row: readonly Scalar[]): string | null {
  const id = row[columns.indexOf("chat_id")];
  if (typeof id !== "string") return null;
  const node = row[columns.indexOf("node_id")];
  const message = row[columns.indexOf("message_id")];
  return chatHref(
    id,
    typeof node === "string" ? node : "",
    typeof message === "string" ? message : "",
    shared,
  );
}
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex (keyboard users need to scroll wide result tables) -->
<div class="table-scroll" tabindex="0" role="region" aria-label="Analysis results">
  <table>
    <thead><tr>{#each result.columns as column, index (index)}<th aria-sort={sort?.column === index ? sort.descending ? "descending" : "ascending" : "none"}><button type="button" onclick={() => sort = { column: index, descending: sort?.column === index && !sort.descending }}>{column.name}{sort?.column === index ? sort.descending ? " ↓" : " ↑" : ""}</button></th>{/each}<th><span class="sr-only">Inspect</span></th></tr></thead>
    <tbody>{#each rows as row (row.index)}{@const link = href(row.cells)}<tr>{#each row.cells as cell, index (index)}<td>{format(cell)}</td>{/each}<td>{#if link}<a href={link}>Open conversation</a>{:else if onselect}<button type="button" onclick={() => onselect?.(row.index)}>Evidence</button>{/if}</td></tr>{/each}</tbody>
  </table>
</div>

<style>
  .table-scroll { overflow: auto; max-height: 460px; border: var(--border-outline); border-radius: var(--radius-5); }
  table { width: 100%; border-collapse: collapse; font-size: 12px; }
  th, td { padding: 12px; text-align: left; border-bottom: var(--border-divider); white-space: nowrap; }
  th { position: sticky; top: 0; background: var(--surface-raised); color: var(--text-muted); }
  td { max-width: 400px; overflow: hidden; text-overflow: ellipsis; }
  button { font: inherit; color: inherit; background: none; border: 0; cursor: pointer; }
  td button, a { color: var(--accent); }
</style>
