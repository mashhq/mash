<script lang="ts">
import GlobeIcon from "phosphor-svelte/lib/GlobeIcon";
import LaptopIcon from "phosphor-svelte/lib/LaptopIcon";
import Icon from "$lib/components/Icon.svelte";
import type { Scoped } from "../lib/queries";
import { scopeName, scopeSentence } from "../lib/scope.svelte";

let { scoped }: { scoped: Scoped | undefined } = $props();
</script>

{#if scoped}
  <span class="scope-n" data-scope={scoped.scope.kind} title={scopeSentence(scoped.scope)}>
    {#if scoped.scope.kind === "all"}<Icon icon={GlobeIcon} size={12} />{:else}<Icon icon={LaptopIcon} size={12} />{/if}
    <span>{scopeName(scoped.scope)}</span>
  </span>
{/if}

<style>
  .scope-n {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin-inline-start: 6px;
    color: var(--text-faint);
    font-size: 12.5px;
    white-space: nowrap;
  }
  .scope-n :global(svg) {
    flex: none;
  }
</style>
