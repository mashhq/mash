<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import PauseIcon from "phosphor-svelte/lib/PauseIcon";
import PlayIcon from "phosphor-svelte/lib/PlayIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import * as Select from "$lib/components/ui/select";
import { agentInfo, agents } from "../lib/agents";
import {
  type Background,
  type BackgroundChange,
  type BackgroundEstimate,
  backgroundEstimate,
  backgroundKey,
  backgroundLine,
  backgroundStatus,
  changeBackground,
  type Exclusion,
  estimateSentence,
  exclusionLabel,
  spendLine,
} from "../lib/background";
import { projectsOptions } from "../lib/projects";
import { chatHref } from "../lib/route.svelte";
import type { Agent } from "../lib/types";

// Background annotation under its setting: one quiet line of where it
// stands, and on request its details: the estimate to approve, the chats
// it is sending, how many are left, today's and this month's spend against
// the limits, pause or resume, and what is left out. Only the person
// approves, pauses and leaves things out, where the dashboard takes their
// decisions (`editable`); elsewhere the details only read.
let {
  editable = true,
  status: given,
  open = $bindable(false),
  estimate = $bindable(),
}: {
  editable?: boolean;
  /** A status to show instead of reading the service's, as stories do. */
  status?: Background;
  /** Whether the details are open. */
  open?: boolean;
  /** The estimate being reviewed, once asked for. */
  estimate?: BackgroundEstimate | undefined;
} = $props();
const client = useQueryClient();
const query = createQuery(() => ({
  queryKey: backgroundKey,
  queryFn: ({ signal }: { signal: AbortSignal }) => backgroundStatus(signal),
  enabled: !given,
  refetchInterval: (q) => (q.state.data?.state === "working" ? 5_000 : 60_000),
}));
const status = $derived(given ?? query.data);
const line = $derived(backgroundLine(status));
let estimating = $state(false);
let acting = $state(false);
let failure = $state("");
let adding = $state("");
const projects = createQuery(() => ({ ...projectsOptions, enabled: open && editable && !given }));
const agentNames = (agent: string): string => agentInfo(agent as Agent).name;

async function act(change: BackgroundChange): Promise<void> {
  if (acting) return;
  acting = true;
  failure = "";
  try {
    client.setQueryData(backgroundKey, await changeBackground(change));
    if (change.action === "approve") estimate = undefined;
  } catch (error) {
    failure = error instanceof Error ? error.message : String(error);
    if (change.action === "approve") estimate = undefined;
  } finally {
    acting = false;
  }
}
async function review(): Promise<void> {
  estimating = true;
  failure = "";
  try {
    estimate = await backgroundEstimate();
  } catch (error) {
    failure = error instanceof Error ? error.message : String(error);
  } finally {
    estimating = false;
  }
}
// The projects and agents that may still be left out, as choices.
const choices = $derived.by(() => {
  const out = new Set((status?.exclusions ?? []).map((e) => `${e.kind}:${e.value}`));
  const agentChoices = Object.keys(agents)
    .filter((agent) => !out.has(`agent:${agent}`))
    .map((agent) => ({ value: `agent:${agent}`, label: `Agent: ${agentNames(agent)}` }));
  const projectChoices = (projects.data?.projects ?? [])
    .filter((project) => !out.has(`project:${project.key}`))
    .map((project) => ({ value: `project:${project.key}`, label: `Project: ${project.name}` }));
  return [...projectChoices, ...agentChoices];
});
function leaveOut(value: string): void {
  const [kind, ...rest] = value.split(":");
  if (kind !== "agent" && kind !== "project") return;
  void act({ action: "exclude", exclusion: { kind, value: rest.join(":") } });
  adding = "";
}
function takeBack(exclusion: Exclusion): void {
  void act({
    action: "include",
    exclusion:
      exclusion.kind === "chat" && exclusion.node_id
        ? { kind: "chat", node_id: exclusion.node_id, value: exclusion.value }
        : { kind: exclusion.kind, value: exclusion.value },
  });
}
</script>

{#if status && status.state !== "off"}
  <div class="bg" class:warn={status.state === "paused" && status.paused?.by === "service"}>
    <p class="meta">{line} <button class="a" type="button" onclick={() => (open = true)}>{status.state === "unapproved" ? "Review the estimate" : "Details"}</button></p>
  </div>
  <Dialog.Root bind:open>
    <Dialog.Content class="h-fit w-[min(560px,94vw)] p-5" aria-describedby={undefined}>
      <Dialog.Title>Background annotation</Dialog.Title>
      <p class="bg-q">{line}</p>
      {#if status.state === "unapproved"}
        <p class="bg-q">Model <code>{status.model}</code> at {status.service}, annotator version {status.annotator_version}{status.approved ? `; you approved ${status.approved.model}, version ${status.approved.annotator_version}, before` : ""}.</p>
        {#if estimate}
          <p class="bg-e">{estimateSentence(estimate)}</p>
        {/if}
        {#if editable}
          <div class="bg-a">
            {#if estimate}
              <button class="btn p" type="button" disabled={acting} onclick={() => estimate && void act({ action: "approve", token: estimate.token })}>{acting ? "Approving…" : "Approve"}</button>
            {:else}
              <button class="btn" type="button" disabled={estimating} onclick={() => void review()}>{estimating ? "Estimating…" : "Estimate"}</button>
            {/if}
          </div>
        {/if}
      {/if}
      {#if status.sending.length}
        <h3 class="bg-h">Noting now</h3>
        <ul class="bg-l">{#each status.sending as chat (chat.node_id + chat.chat_id)}<li><a class="a" href={chatHref(chat.chat_id, chat.node_id)}>{chat.title ?? chat.chat_id}</a></li>{/each}</ul>
      {/if}
      <dl class="bg-d">
        <dt>Quiet chats left</dt><dd>{status.ready.toLocaleString()}</dd>
        <dt>Waiting to go quiet</dt><dd>{status.active.toLocaleString()} <span class="meta">({status.idle_minutes} minutes)</span></dd>
        {#if status.today}<dt>Today</dt><dd>{spendLine(status.today)}</dd>{/if}
        {#if status.month}<dt>This month</dt><dd>{spendLine(status.month)}</dd>{/if}
      </dl>
      {#if editable && status.state !== "unapproved"}
        <div class="bg-a">
          {#if status.state === "paused"}
            <button class="btn" type="button" disabled={acting} onclick={() => void act({ action: "resume" })}><Icon icon={PlayIcon} size={13} />Resume</button>
          {:else}
            <button class="btn" type="button" disabled={acting} onclick={() => void act({ action: "pause" })}><Icon icon={PauseIcon} size={13} />Pause</button>
          {/if}
        </div>
      {/if}
      <h3 class="bg-h">Left out</h3>
      {#if status.exclusions.length}
        <ul class="bg-l">
          {#each status.exclusions as exclusion (exclusion.kind + exclusion.node_id + exclusion.value)}
            <li>{exclusionLabel(exclusion, agentNames)}{#if editable}<button class="bg-x" type="button" aria-label={`Take back: ${exclusionLabel(exclusion, agentNames)}`} disabled={acting} onclick={() => takeBack(exclusion)}><Icon icon={XIcon} size={12} /></button>{/if}</li>
          {/each}
        </ul>
      {:else}
        <p class="bg-q">Nothing. Leave a chat out from its notes' menu.</p>
      {/if}
      {#if editable && choices.length}
        <Select.Root type="single" value={adding} onValueChange={leaveOut}>
          <Select.Trigger aria-label="Leave a project or agent out">Leave a project or agent out</Select.Trigger>
          <Select.Content>{#each choices as choice (choice.value)}<Select.Item value={choice.value} label={choice.label} />{/each}</Select.Content>
        </Select.Root>
      {/if}
      {#if failure}<p class="bg-f" role="alert">{failure}</p>{/if}
      <div class="bg-a"><Dialog.Close class="btn">Close</Dialog.Close></div>
    </Dialog.Content>
  </Dialog.Root>
{/if}

<style>
  .bg .meta {
    margin: 0;
  }
  .bg.warn .meta {
    color: var(--status-warn-text);
  }
  .bg-q,
  .bg-e {
    margin: 10px 0;
    color: var(--text-muted);
    font-size: 13px;
    line-height: 1.5;
  }
  .bg-e,
  .bg-q code {
    color: var(--text-strong);
    overflow-wrap: anywhere;
  }
  .bg-h {
    margin: 14px 0 6px;
    color: var(--text-strong);
    font-size: 13px;
    font-weight: var(--weight-label);
  }
  .bg-l {
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: 13px;
  }
  .bg-l li {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 3px 0;
    color: var(--text-body);
  }
  .bg-x {
    display: inline-flex;
    padding: 2px;
    border: 0;
    background: none;
    color: var(--text-muted);
    cursor: pointer;
  }
  .bg-d {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 4px 14px;
    margin: 12px 0;
    font-size: 13px;
  }
  .bg-d dt {
    color: var(--text-muted);
  }
  .bg-d dd {
    margin: 0;
    color: var(--text-body);
  }
  .bg-f {
    margin: 12px 0 0;
    color: var(--status-bad-text);
    font-size: 13px;
  }
  .bg-a {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 12px;
  }
</style>
