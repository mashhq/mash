<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import HardDrivesIcon from "phosphor-svelte/lib/HardDrivesIcon";
import Icon from "$lib/components/Icon.svelte";
import { agoLabel } from "../lib/browse";
import { serviceIssues } from "../lib/health";
import { serviceAccessOptions, serviceOptions } from "../lib/services.svelte";
import AgentSetupList from "./AgentSetupList.svelte";
import IssueCard from "./IssueCard.svelte";
import MoreDetails from "./MoreDetails.svelte";
import ServiceRows from "./ServiceRows.svelte";
import SetupLink from "./SetupLink.svelte";
import ToneIcon from "./ToneIcon.svelte";

// What a machine's own dashboard reports: its agents' setup and its services,
// each a line when all is well, a card for what needs doing, and the rest
// behind Details.
let { machineId }: { machineId: string } = $props();
const access = createQuery(() => serviceAccessOptions);
const enabled = $derived(access.data !== undefined);
const fleet = createQuery(() => serviceOptions(enabled));
const machine = $derived(fleet.data?.find((machine) => machine.id === machineId));
const issues = $derived(machine ? serviceIssues([machine]) : []);
</script>

{#if machine?.reachable}
  <AgentSetupList {machineId} {enabled}>
    {#snippet action()}<SetupLink {machineId} />{/snippet}
  </AgentSetupList>
{/if}
<section class="sec" aria-label="Services">
  <h2 class="h2"><Icon icon={HardDrivesIcon} size={15} />Services</h2>
  {#if fleet.isPending && enabled}<p class="meta" role="status">Checking services…</p>{/if}
  {#if fleet.error}<p class="meta" role="alert">{fleet.error.message}</p>{/if}
  {#if fleet.data && !machine}<p class="meta">This machine is not in the dashboard's services configuration, so its services and agent setup are not reported.</p>{/if}
  {#each issues as issue (issue.id)}<IssueCard {issue} />{/each}
  {#if machine?.reachable}
    {#if !issues.length}<p class="meta mx-ok"><ToneIcon tone="ok" size={13} />Nothing needs attention.</p>{/if}
    <MoreDetails>
      <ServiceRows machines={[machine]} showMachine={false} />
      <p class="meta">Checked {agoLabel(machine.checked_at * 1000, Date.now())}.</p>
      {#each machine.warnings as warning (warning)}<p class="meta">{warning}</p>{/each}
    </MoreDetails>
  {/if}
</section>

<style>
  .mx-ok {
    display: flex;
    align-items: center;
    gap: 7px;
  }
</style>
