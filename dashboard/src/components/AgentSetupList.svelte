<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import RobotIcon from "phosphor-svelte/lib/RobotIcon";
import type { Snippet } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import { setupOptions } from "../lib/agentSetup";
import { agentInfo, agents } from "../lib/agents";
import { agentIssues, type Fix, olderSessions, readyAgents } from "../lib/health";
import { repairs } from "../lib/repairs.svelte";
import { serviceOptions } from "../lib/services.svelte";
import AgentChecks from "./AgentChecks.svelte";
import AgentMark from "./AgentMark.svelte";
import IssueCard from "./IssueCard.svelte";
import MoreDetails from "./MoreDetails.svelte";
import PluginFix from "./PluginFix.svelte";
import ToneIcon from "./ToneIcon.svelte";

// One machine's agent setup, quietly: a line per agent that is ready, a card
// for each thing to do (agents needing the same fix share one), and every
// check behind one Details. The same section on every page that shows it.
let {
  machineId,
  enabled,
  title = "Agent setup",
  note = "Ragabond reads settings and files for this; it does not start the agents.",
  action,
  details,
  detailsOpen = false,
}: {
  machineId: string;
  enabled: boolean;
  title?: string;
  note?: string;
  /** Beside the heading, such as the way to connect another agent. */
  action?: Snippet;
  /** More for the Details, such as the build a page was read from. */
  details?: Snippet;
  /** Whether Details starts open. */
  detailsOpen?: boolean;
} = $props();
const setup = createQuery(() => setupOptions(machineId, enabled));
const fleet = createQuery(() => serviceOptions(enabled));
const machine = $derived(fleet.data?.find((entry) => entry.id === machineId));
const issues = $derived(setup.data ? agentIssues(setup.data, machineId) : []);
const ready = $derived(setup.data ? readyAgents(setup.data) : []);
const older = $derived(machine ? olderSessions(machine) : null);
// Once the plugin fix worked, its reminder to restart stays after a check clears the issue.
const reminder = $derived(
  !!repairs[machineId]?.ok && !issues.some((issue) => issue.fix.kind === "plugin"),
);
</script>

{#snippet plugin(fix: Extract<Fix, { kind: "plugin" }>)}
  <PluginFix machine={fix.machine} build={fix.build} agentName={fix.agents} byHand={fix.byHand} />
{/snippet}

<section class="sec as" aria-label={title}>
  <div class="hd"><h2 class="h2"><Icon icon={RobotIcon} size={15} />{title}</h2>{#if action}{@render action()}{/if}</div>
  {#if setup.isPending && enabled}<p class="meta" role="status">Checking agent setup on {machineId}…</p>{/if}
  {#if setup.error}<p class="meta"><span class="warn" role="alert">Agent setup on {machineId} is unavailable.</span> A machine running an older Ragabond cannot report its setup; update it, then check again.</p>{/if}
  {#each issues as issue (issue.id)}
    <IssueCard {issue} {plugin} />
  {/each}
  {#if reminder && setup.data}
    <div class="card tight"><PluginFix machine={machineId} build={setup.data.build} agentName="the agent" byHand={null} /></div>
  {/if}
  {#if ready.length}
    <ul class="card as-list">
      {#each ready as agent (agent.agent)}
        <li><AgentMark agent={agent.agent} size="sm" /><strong>{agentInfo(agent.agent).name}</strong><span class="as-st"><ToneIcon tone="ok" size={13} />Ready</span></li>
      {/each}
    </ul>
  {:else if setup.data && !issues.length}
    <p class="meta" role="status">No agents are set up on {machineId} yet, so Ragabond reads no chat history there.</p>
  {/if}
  {#if older}<p class="meta as-note"><ToneIcon tone="idle" size={13} />{older}</p>{/if}
  {#if setup.data || details}
    <MoreDetails open={detailsOpen}>
      {#if setup.data}<AgentChecks setup={setup.data} />{/if}
      {#if note}<p class="meta">{note}</p>{/if}
      {#if setup.data}<p class="meta">Checked by build <span class="mono">{setup.data.build.slice(0, 8)}</span> on {machineId}.</p>{/if}
      {#if details}{@render details()}{/if}
    </MoreDetails>
  {/if}
</section>

<style>
  .as {
    gap: 10px;
  }
  .as-list {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .as-list li {
    display: flex;
    align-items: center;
    gap: 9px;
    min-height: 42px;
    padding: 6px 14px;
    font-size: 13.5px;
  }
  .as-list li + li {
    border-top: var(--border-divider);
  }
  .as-list strong {
    flex: 1;
    min-width: 0;
    font-weight: var(--weight-label);
    color: var(--text-strong);
  }
  .as-st {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .as-note {
    display: flex;
    align-items: flex-start;
    gap: 7px;
  }
  .as-note > :global(.tone-i) {
    margin-top: 2px;
  }
</style>
