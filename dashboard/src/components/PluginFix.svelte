<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import Icon from "$lib/components/Icon.svelte";
import type { SetupFix } from "../lib/agentSetup";
import { repairs, setRepair } from "../lib/repairs.svelte";
import CommandCopy from "./CommandCopy.svelte";
import PluginRepair from "./PluginRepair.svelte";

// The plugin fix as an issue's one fix: the button that does it, and the
// same steps by hand folded away for when the button cannot.
let {
  machine,
  build,
  agentName,
  byHand,
}: { machine: string; build: string; agentName: string; byHand: SetupFix | null } = $props();
const result = $derived(repairs[machine]);
</script>

<PluginRepair machineId={machine} {build} {agentName} {result} onresult={(next) => setRepair(machine, next)} />
{#if byHand}
  <details class="fold lite" open={result?.ok === false}>
    <summary><Icon icon={CaretRightIcon} class="cv" size={14} />Do it by hand</summary>
    <div>
      <ol class="pf-steps">
        {#each byHand.steps as step, index (step)}
          <li>{step}{#if byHand.command && index === byHand.commandStep}<CommandCopy text={byHand.command} />{/if}</li>
        {/each}
      </ol>
    </div>
  </details>
{/if}

<style>
  .pf-steps {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding-left: 18px;
    font-size: 13px;
    color: var(--text-body);
  }
  .pf-steps :global(.cc) {
    margin-top: 6px;
  }
</style>
