<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import type { Snippet } from "svelte";
import Icon from "$lib/components/Icon.svelte";

// The one disclosure an area keeps everything else behind: the check by
// check list, process IDs, when it was checked and by which build, and the
// notes about what a check covers. Closed unless the reader opens it.
let {
  label = "Details",
  open = false,
  children,
}: { label?: string; open?: boolean; children: Snippet } = $props();
</script>

<details class="fold lite more" {open}>
  <summary><Icon icon={CaretRightIcon} class="cv" size={14} />{label}</summary>
  <div class="more-b">{@render children()}</div>
</details>

<style>
  .more > summary {
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .more-b {
    display: flex;
    flex-direction: column;
    gap: 12px;
    font-size: 13px;
    color: var(--text-body);
  }
  .more-b :global(p) {
    margin: 0;
  }
</style>
