<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import MinusCircleIcon from "phosphor-svelte/lib/MinusCircleIcon";
import TrashIcon from "phosphor-svelte/lib/TrashIcon";
import WarningIcon from "phosphor-svelte/lib/WarningIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Select from "$lib/components/ui/select";
import { read } from "../lib/api";
import {
  approveConnection,
  type Change,
  changeMachine,
  lastPublish,
  machineState,
} from "../lib/server";

// Managing the server's machines with the admin key saved on this machine.
const client = useQueryClient();
const overview = createQuery(() => ({
  queryKey: ["server-admin"],
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    read("/api/server/admin", new URLSearchParams(), signal),
}));
const requests = createQuery(() => ({
  queryKey: ["server-admin", "connections"],
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    read("/api/server/admin/connections", new URLSearchParams(), signal),
  refetchInterval: 3000,
  retry: false,
}));
const groups = $derived([
  ...new Set(overview.data?.machines.map((machine) => machine.group_id) ?? []),
]);

let selectedGroup = $state("");
const group = $derived(groups.length === 1 ? (groups[0] ?? "") : selectedGroup);
let busy = $state(false);
let failure = $state("");
/** The machine whose deletion is being confirmed, and the name typed so far. */
let deleting = $state<{ group: string; node: string } | null>(null);
let typed = $state("");

async function act(change: Change, group: string, node: string, confirm?: string): Promise<void> {
  failure = "";
  busy = true;
  try {
    await changeMachine(change, group, node, confirm);
    deleting = null;
    typed = "";
    await client.invalidateQueries({ queryKey: ["server-admin"] });
    await client.invalidateQueries({ queryKey: ["server"] });
  } catch (error) {
    failure = error instanceof Error ? error.message : String(error);
  } finally {
    busy = false;
  }
}

async function approve(code: string, replace: boolean): Promise<void> {
  busy = true;
  failure = "";
  try {
    await approveConnection(code, group, replace);
    await client.invalidateQueries({ queryKey: ["server-admin"] });
    await client.invalidateQueries({ queryKey: ["server"] });
  } catch (error) {
    failure = error instanceof Error ? error.message : String(error);
  } finally {
    busy = false;
  }
}
</script>

<div class="adm" aria-label="Manage the server's machines">
  {#if overview.error}<p class="warn" role="alert">{overview.error.message}</p>{/if}
  {#if overview.data}
    {@const data = overview.data}
    <section class="card flex flex-col gap-3" aria-label="Connection requests">
      <h2 class="adm-h">Connection requests</h2>
      {#if requests.error}
        <p class="warn" role="alert">{requests.error.message}</p>
      {:else if requests.data?.length}
        <p class="meta">Approve only if the machine name and code match the screen on the computer you’re connecting. The machine will be able to read this group’s history.</p>
        {#if groups.length > 1}
          <Select.Root type="single" bind:value={selectedGroup}>
            <Select.Trigger aria-label="Group to connect to">{selectedGroup || "Choose a group"}</Select.Trigger>
            <Select.Content>
              {#each groups as option (option)}
                <Select.Item value={option} label={option} />
              {/each}
            </Select.Content>
          </Select.Root>
        {/if}
        <ul class="flex flex-col gap-3">
          {#each requests.data as request (request.code)}
            {@const existing = data.machines.find((machine) => machine.group_id === group && machine.node_id === request.node_id)}
            <li class="flex flex-wrap items-center gap-2">
              <strong>{request.node_id}</strong><code class="i">{request.code}</code>
              {#if existing?.state === "configured"}
                <span class="meta">Name reserved by the server’s configuration.</span>
              {:else if existing}
                <button class="btn sm" type="button" disabled={busy || (existing.state === "removed" && existing.delete_requested)} onclick={() => approve(request.code, true)}>Approve and replace credential</button>
              {:else}
                <button class="btn p sm" type="button" disabled={busy || !group} onclick={() => approve(request.code, false)}>Approve</button>
              {/if}
            </li>
          {/each}
        </ul>
      {:else if requests.isSuccess}
        <p class="meta">No requests yet. Start one from Setup on the computer you want to connect.</p>
      {/if}
    </section>
    {#if failure}<p class="warn" role="alert">{failure}</p>{/if}
    <h2 class="adm-h">Machines in {groups.join(", ")}</h2>
    <ul class="card pad0 adm-list" aria-label="Machines">
      {#each data.machines as machine (`${machine.group_id}/${machine.node_id}`)}
        <li>
          <span class="adm-who"><strong>{machine.node_id}</strong>
          <span class="meta">{machine.group_id} · {machineState(machine, data.now)} · {lastPublish(machine)}{#if machine.fingerprint} · credential …{machine.fingerprint}{/if}</span></span>
          {#if machine.state !== "configured"}
            <span class="adm-acts">
            {#if machine.state === "removed"}
              <button class="btn sm danger" type="button" disabled={busy || machine.delete_requested} onclick={() => { deleting = { group: machine.group_id, node: machine.node_id }; typed = ""; }}><Icon icon={TrashIcon} size={14} />Delete its history</button>
            {:else}
              <button class="btn sm danger" type="button" disabled={busy} onclick={() => act("remove", machine.group_id, machine.node_id)}><Icon icon={MinusCircleIcon} size={14} />Remove</button>
            {/if}
            </span>
          {/if}
        </li>
      {/each}
    </ul>
    {#if deleting}
      {@const target = deleting}
      <form class="card adm-del" aria-label="Delete history from {target.node}" onsubmit={(event) => { event.preventDefault(); void act("delete", target.group, target.node, typed); }}>
        <p class="adm-warn"><Icon icon={WarningIcon} size={15} state="strong" /><span><strong>This permanently deletes all history uploaded by {target.node}</strong>, including its chats, messages, memories and attachments, from the server and search. It can’t be undone. The agents’ original histories stay on {target.node}.</span></p>
        <label class="adm-l" for="confirm-delete">Type {target.node} to confirm</label>
        <input id="confirm-delete" class="field" autocomplete="off" spellcheck="false" bind:value={typed} />
        <div class="adm-acts">
          <button class="btn p danger" type="submit" disabled={typed !== target.node || busy}><Icon icon={TrashIcon} size={14} state="strong" />Delete history from {target.node}</button>
          <button class="btn" type="button" onclick={() => (deleting = null)}>Cancel</button>
        </div>
      </form>
    {/if}
    <p class="meta">Removing a machine stops its credential at once. Its uploaded history stays searchable until you delete it.</p>
    {#if data.actions.length}
      <h2 class="adm-h">Recent admin actions</h2>
      <ul class="card pad0 adm-log" aria-label="Recent admin actions">
        {#each data.actions.slice(0, 10) as action (`${action.at}-${action.target}-${action.action}`)}
          <li class="meta"><time>{new Date(action.at * 1000).toLocaleString(undefined, { dateStyle: "short", timeStyle: "short" })}</time> · {action.action} {action.target} · key {action.key}{action.from ? ` from ${action.from}` : ""}</li>
        {/each}
      </ul>
    {/if}
  {/if}
</div>

<style>
  .adm {
    display: flex;
    flex-direction: column;
    gap: 18px;
    font-size: 13.5px;
    line-height: 1.5;
  }
  .adm > :global(*),
  .adm :global(.card) > :global(*) {
    margin: 0;
  }
  .adm-del {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 18px 20px;
  }
  .adm-l {
    font-weight: var(--weight-label);
    color: var(--text-strong);
  }
  .adm-del {
    border-color: var(--memory-ring);
    box-shadow: var(--memory-glow);
  }
  .adm-del :global(.btn) {
    align-self: flex-start;
  }
  .adm-h {
    margin-bottom: -8px !important;
    font-size: 14px;
    font-weight: var(--weight-strong);
    color: var(--text-strong);
  }
  .adm-list li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    padding: 13px 16px;
  }
  .adm-list li + li,
  .adm-log li + li {
    border-top: var(--border-divider);
  }
  .adm-who {
    display: flex;
    flex: 1 1 300px;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .adm-who strong {
    color: var(--text-strong);
  }
  .adm-who .meta {
    font-size: 12.5px;
    overflow-wrap: anywhere;
  }
  .adm-acts {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .adm-warn {
    display: flex;
    gap: 9px;
    color: var(--status-warn-text);
  }
  .adm-warn :global(svg) {
    flex: none;
    margin-top: 3px;
  }
  .adm-del .field {
    max-width: 300px;
  }
  .adm-log li {
    padding: 10px 16px;
    font-size: 12.5px;
  }
  .adm-log time {
    font-family: var(--type-mono);
  }
</style>
