<script lang="ts">
import { useQueryClient } from "@tanstack/svelte-query";
import * as Dialog from "$lib/components/ui/dialog";
import * as Select from "$lib/components/ui/select";
import { type Identifier, keyOf, ProjectRefused, sendEdit } from "../lib/projects";

// Detach: remove one alias, so an address or a folder stands alone again.
// Nothing is deleted: its chats and memories count as its own project. An
// address Mash joined by itself is not joined again. With one `choices`
// entry the dialog confirms it; with several it asks which.
let {
  open = $bindable(false),
  name,
  choices,
  revision,
}: {
  open?: boolean;
  /** The project it leaves. */
  name: string;
  choices: readonly Identifier[];
  revision: string;
} = $props();
const client = useQueryClient();
let chosen = $state("");
let saving = $state(false);
let failure = $state("");
$effect(() => {
  if (open) {
    chosen = choices.length === 1 ? keyOf(choices[0] as Identifier) : "";
    failure = "";
  }
});
const picked = $derived(choices.find((identifier) => keyOf(identifier) === chosen));
const label = (identifier: Identifier) =>
  identifier.kind === "folder" ? `${identifier.path} on ${identifier.node_id}` : identifier.address;

async function detach(): Promise<void> {
  if (!picked || saving) return;
  saving = true;
  failure = "";
  try {
    await sendEdit({ revision, move: null, change: { action: "detach", identifier: picked } });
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
    <Dialog.Title>Detach from {name}</Dialog.Title>
    {#if choices.length > 1}
      <p class="dt-q">Choose the address or folder that should stand alone.</p>
      <Select.Root type="single" value={chosen} onValueChange={(value) => (chosen = value)}>
        <Select.Trigger aria-label="Address or folder to detach">{picked ? label(picked) : "Choose one"}</Select.Trigger>
        <Select.Content class="z-80">{#each choices as identifier (keyOf(identifier))}<Select.Item value={keyOf(identifier)} label={label(identifier)} />{/each}</Select.Content>
      </Select.Root>
    {:else if picked}
      <p class="dt-q"><code>{label(picked)}</code></p>
    {/if}
    {#if picked}<p class="dt-q">Its chats and memories will count as a project of their own. Nothing is deleted, and adding it again undoes this.</p>{/if}
    {#if failure}<p class="dt-f" role="alert">{failure}</p>{/if}
    <div class="dt-a">
      <Dialog.Close class="btn">Cancel</Dialog.Close>
      <button class="btn p" type="button" disabled={!picked || saving} onclick={detach}>{saving ? "Saving…" : "Detach"}</button>
    </div>
  </Dialog.Content>
</Dialog.Root>

<style>
  .dt-q {
    margin: 10px 0;
    color: var(--text-muted);
    font-size: 13px;
    line-height: 1.5;
  }
  .dt-q code {
    overflow-wrap: anywhere;
    color: var(--text-strong);
  }
  .dt-f {
    margin: 12px 0 0;
    color: var(--status-bad-text);
    font-size: 13px;
  }
  .dt-a {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 18px;
  }
</style>
