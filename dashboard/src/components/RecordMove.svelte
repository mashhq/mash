<script lang="ts">
import { useQueryClient } from "@tanstack/svelte-query";
import * as Dialog from "$lib/components/ui/dialog";
import * as Select from "$lib/components/ui/select";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import {
  type Choice,
  type Moved,
  moveSummary,
  ProjectRefused,
  scopeOf,
  sendEdit,
} from "../lib/projects";
import type { Wire } from "../lib/routes";

// Move: "these belong somewhere else". A project's memories, all of them or
// one kind, go to another project or to no project. Always a preview first,
// naming what would move; the confirm names that preview, and Mash refuses
// it if the selection changed since. A moved memory keeps where it came
// from, so moving it back undoes the move.
let {
  open = $bindable(false),
  from,
  choices,
  revision,
}: {
  open?: boolean;
  from: { readonly key: string; readonly name: string };
  choices: readonly Choice[];
  revision: string;
} = $props();
const PERSONAL = "personal";
const client = useQueryClient();
let kind = $state("");
let target = $state("");
let preview = $state<Moved | null>(null);
let done = $state<Moved | null>(null);
let busy = $state(false);
let failure = $state("");
$effect(() => {
  if (open) {
    kind = "";
    target = "";
    preview = null;
    done = null;
    failure = "";
  }
});
const targetName = $derived(
  target === PERSONAL
    ? "no project"
    : (choices.find((choice) => choice.key === target)?.name ?? ""),
);
const to = $derived<Wire["Scope"]>(target === PERSONAL ? { kind: "personal" } : scopeOf(target));
function request(confirm?: string): Wire["RecordMoveRequest"] {
  return {
    from: scopeOf(from.key),
    to,
    ...(kind ? { kind: kind as Wire["Kind"] } : {}),
    ...(confirm ? { confirm } : {}),
  };
}

async function step(confirm?: string): Promise<void> {
  if (!target || busy) return;
  busy = true;
  failure = "";
  try {
    const answer = await sendEdit({ revision, change: null, move: request(confirm) });
    if (confirm) done = answer.moved ?? null;
    else preview = answer.moved ?? null;
  } catch (error) {
    failure = error instanceof ProjectRefused ? error.message : "Mash did not take the change.";
    preview = null;
  } finally {
    busy = false;
    if (confirm) {
      await client.invalidateQueries({ queryKey: ["projects"] });
      await client.invalidateQueries({ queryKey: ["records"] });
    }
  }
}
</script>

<Dialog.Root bind:open>
  <Dialog.Content class="h-fit w-[min(500px,94vw)] p-5" aria-describedby={undefined}>
    <Dialog.Title>Move memories from {from.name}</Dialog.Title>
    {#if done}
      <p class="mv-q" role="status">{moveSummary(done)} moved to {targetName}. Moving them back undoes it.</p>
      <div class="mv-a"><Dialog.Close class="btn p">Done</Dialog.Close></div>
    {:else}
      <p class="mv-q">Memories saved under any address or folder of {from.name}. Each keeps its review, evidence and where it came from.</p>
      <p class="mv-l">Which</p>
      <ToggleGroup.Root type="single" value={kind} onValueChange={(value) => { kind = value; preview = null; }} aria-label="Which memories">
        <ToggleGroup.Item value="">All</ToggleGroup.Item>
        <ToggleGroup.Item value="decision">Decisions</ToggleGroup.Item>
        <ToggleGroup.Item value="preference">Preferences</ToggleGroup.Item>
        <ToggleGroup.Item value="note">Notes</ToggleGroup.Item>
      </ToggleGroup.Root>
      <p class="mv-l">To</p>
      <Select.Root type="single" value={target} onValueChange={(value) => { target = value; preview = null; }}>
        <Select.Trigger aria-label="Move to">{targetName || "Choose where they go"}</Select.Trigger>
        <Select.Content class="z-80">
          {#each choices.filter((choice) => choice.key !== from.key) as choice (choice.key)}<Select.Item value={choice.key} label={choice.name} />{/each}
          <Select.Item value={PERSONAL} label="No project (yours everywhere)" />
        </Select.Content>
      </Select.Root>
      {#if preview}
        <div class="mv-p" role="status">
          <b>{moveSummary(preview)} from {from.name} to {targetName}.</b>
          {#if preview.elsewhere}<p>{preview.elsewhere.toLocaleString()} saved on another machine stay, because a folder belongs to one machine.</p>{/if}
        </div>
      {/if}
      {#if failure}<p class="mv-f" role="alert">{failure}</p>{/if}
      <div class="mv-a">
        <Dialog.Close class="btn">Cancel</Dialog.Close>
        {#if preview && preview.records.length}
          <button class="btn p" type="button" disabled={busy} onclick={() => step(preview?.revision)}>{busy ? "Moving…" : `Move ${preview.records.length.toLocaleString()}`}</button>
        {:else}
          <button class="btn p" type="button" disabled={!target || busy || preview !== null} onclick={() => step()}>{busy ? "Checking…" : "Preview"}</button>
        {/if}
      </div>
    {/if}
  </Dialog.Content>
</Dialog.Root>

<style>
  .mv-q {
    margin: 10px 0;
    color: var(--text-muted);
    font-size: 13px;
    line-height: 1.5;
  }
  .mv-l {
    margin: 14px 0 6px;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: var(--weight-label);
  }
  .mv-p {
    margin-top: 14px;
    padding: 10px 12px;
    border: var(--border-outline);
    border-radius: var(--radius-5);
    color: var(--text-strong);
    font-size: 13px;
  }
  .mv-p p {
    margin: 6px 0 0;
    color: var(--text-muted);
  }
  .mv-f {
    margin: 12px 0 0;
    color: var(--status-bad-text);
    font-size: 13px;
  }
  .mv-a {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 18px;
  }
</style>
