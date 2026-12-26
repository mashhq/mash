<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import Icon from "$lib/components/Icon.svelte";

// The Memory page's one line about the queue, shown only while something
// waits: how many, and the way to them. A memory that needs nothing says
// nothing.
let { count }: { count: number } = $props();
</script>

{#if count > 0}
  <p class="ny"><span><b>{count.toLocaleString()}</b> {count === 1 ? "needs" : "need"} you</span><a href="#/records/review">Review<Icon icon={CaretRightIcon} size={14} /></a></p>
{/if}

<style>
  .ny {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 12px;
    padding: 9px 14px;
    border: var(--border-outline);
    border-left: 2px solid var(--linked-line);
    border-radius: var(--radius-5);
    background: var(--surface-raised);
    font-size: 13px;
    color: var(--text-body);
  }
  b {
    font-weight: var(--weight-strong);
    color: var(--text-strong);
  }
  a {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    font-weight: var(--weight-label);
    color: var(--text-body);
  }
  a:hover {
    color: var(--text-strong);
  }
</style>
