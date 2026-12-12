<script lang="ts">
import FolderIcon from "phosphor-svelte/lib/FolderIcon";
import Icon from "$lib/components/Icon.svelte";
import { agents } from "../lib/agents";
import { whenLabel } from "../lib/browse";
import { agentHref, machineHref, projectHref } from "../lib/route.svelte";
import type { ChatSummary } from "../lib/types";
import AgentMark from "./AgentMark.svelte";
import MachineIcon from "./MachineIcon.svelte";

// The agent, machine and project of a chat, as quiet words or as chips, then its time.
let {
  chat,
  extra = "",
  agentMark = false,
}: {
  chat: ChatSummary;
  extra?: string;
  /** Outlined chips, as a chat's header shows them: the agent with its mark,
   * its machine and its project, each a link to its page. */
  agentMark?: boolean;
} = $props();
const now = Date.now();
</script>

<span class="mts">
  {#if agentMark}
    <a class="mt chip agent" href={agentHref(chat.agent)}><AgentMark agent={chat.agent} size="sm" />{agents[chat.agent].name}</a>
    <a class="mt chip" href={machineHref(chat.machine)}><MachineIcon machine={chat.machine} size={14} />{chat.machine}</a>
    {#if chat.projectKey}<a class="mt chip" href={projectHref(chat.projectKey)} title={chat.project || undefined}><Icon icon={FolderIcon} size={14} />{chat.projectName}</a>{/if}
  {:else}
    <span class="mt"><AgentMark agent={chat.agent} size="sm" />{agents[chat.agent].name}</span>
    <span class="mt"><MachineIcon machine={chat.machine} size={12} />{chat.machine}</span>
    {#if chat.projectKey}<span class="mt"><Icon icon={FolderIcon} size={12} />{chat.projectName}</span>{/if}
  {/if}
  <span class="mtx">{whenLabel(chat.updatedMs, now)}</span>
  {#if extra}<span class="mtx">{extra}</span>{/if}
</span>
