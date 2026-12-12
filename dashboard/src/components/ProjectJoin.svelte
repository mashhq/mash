<script lang="ts">
import { useQueryClient } from "@tanstack/svelte-query";
import * as Dialog from "$lib/components/ui/dialog";
import * as Select from "$lib/components/ui/select";
import {
  type Choice,
  type Identifier,
  identifierOf,
  ProjectRefused,
  sendEdit,
} from "../lib/projects";
import ProjectTile from "./ProjectTile.svelte";

// Link: "these are the same thing". One alias row joins an address or a
// folder to a project; nothing is rewritten, and Detach undoes it. `into`
// adds the chosen thing to the project named by `fixed` (Merge, on a
// project's page); otherwise `fixed` is added to the project chosen here
// (Add to a project, for a folder that is in none).
let {
  open = $bindable(false),
  fixed,
  into = false,
  choices,
  revision,
}: {
  open?: boolean;
  /** The project or folder the dialog is about, by key and name. */
  fixed: { readonly key: string; readonly name: string };
  into?: boolean;
  choices: readonly Choice[];
  revision: string;
} = $props();
const client = useQueryClient();
let chosen = $state("");
let saving = $state(false);
let failure = $state("");
const picked = $derived(choices.find((project) => project.key === chosen));
$effect(() => {
  if (open) {
    chosen = "";
    failure = "";
  }
});

async function join(): Promise<void> {
  if (!picked || saving) return;
  const identifier: Identifier = identifierOf(into ? picked.key : fixed.key);
  const project: Identifier = identifierOf(into ? fixed.key : picked.key);
  saving = true;
  failure = "";
  try {
    await sendEdit({ revision, move: null, change: { action: "join", identifier, project } });
    open = false;
  } catch (error) {
    failure = error instanceof ProjectRefused ? error.message : "Mash did not take the change.";
  } finally {
    saving = false;
    await client.invalidateQueries({ queryKey: ["projects"] });
    await client.invalidateQueries({ queryKey: ["catalog"] });
  }
}
</script>

<Dialog.Root bind:open>
  <Dialog.Content class="h-fit w-[min(480px,94vw)] p-5" aria-describedby={undefined}>
    <Dialog.Title>{into ? `Merge another project into ${fixed.name}` : "Add to a project"}</Dialog.Title>
    <p class="pj-q">{#if into}Its addresses and folders join {fixed.name}, which keeps its name, icon and colour.{:else}<code>{fixed.name}</code> joins the project you choose. Its chats and memories are counted there.{/if}</p>
    <Select.Root type="single" value={chosen} onValueChange={(value) => (chosen = value)}>
      <Select.Trigger aria-label={into ? "Project to merge" : "Project to join"}>{picked?.name ?? "Choose a project"}</Select.Trigger>
      <Select.Content class="z-80">{#each choices as project (project.key)}<Select.Item value={project.key} label={project.name} />{/each}</Select.Content>
    </Select.Root>
    {#if picked}
      <p class="pj-p"><ProjectTile colour={into ? null : picked.colour} icon={into ? null : picked.icon} size="mini" />{#if into}{picked.name}’s {picked.chats.toLocaleString()} chats and {picked.records.toLocaleString()} memories will count as {fixed.name}’s. Agents in either will share memory.{:else}{fixed.name} will count as part of {picked.name}. Agents there will share memory.{/if} Nothing is rewritten; detaching it undoes this.</p>
    {/if}
    {#if failure}<p class="pj-f" role="alert">{failure}</p>{/if}
    <div class="pj-a">
      <Dialog.Close class="btn">Cancel</Dialog.Close>
      <button class="btn p" type="button" disabled={!picked || saving} onclick={join}>{saving ? "Saving…" : into ? "Merge" : "Add"}</button>
    </div>
  </Dialog.Content>
</Dialog.Root>

<style>
  .pj-q,
  .pj-p {
    margin: 8px 0 14px;
    color: var(--text-muted);
    font-size: 13px;
    line-height: 1.5;
  }
  .pj-p {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    margin: 14px 0 0;
    padding: 10px 12px;
    border: var(--border-outline);
    border-radius: var(--radius-5);
    color: var(--text-body);
  }
  .pj-q code {
    overflow-wrap: anywhere;
  }
  .pj-f {
    margin: 12px 0 0;
    color: var(--status-bad-text);
    font-size: 13px;
  }
  .pj-a {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 18px;
  }
</style>
