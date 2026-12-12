<script lang="ts">
import { useQueryClient } from "@tanstack/svelte-query";
import FolderIcon from "phosphor-svelte/lib/FolderIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import {
  type Colour,
  colours,
  colourTint,
  identifierOf,
  ProjectRefused,
  sendEdit,
} from "../lib/projects";
import { tintColor, topicIconNames, topicIcons } from "../lib/topicIcons";
import ProjectTile from "./ProjectTile.svelte";

// Rename or restyle: the name, palette colour and topic icon the person gives
// a project. They are drawn in the content only (rows, tiles, a project's
// page), never in the rail. "None" clears a colour or an icon.
let {
  open = $bindable(false),
  project,
  revision,
}: {
  open?: boolean;
  project: {
    readonly key: string;
    readonly name: string;
    readonly colour: Colour | null;
    readonly icon: string | null;
  };
  revision: string;
} = $props();
const client = useQueryClient();
let name = $state("");
let colour = $state("");
let icon = $state("");
let saving = $state(false);
let failure = $state("");
$effect(() => {
  if (open) {
    name = project.name;
    colour = project.colour ?? "";
    icon = project.icon ?? "";
    failure = "";
  }
});
const valid = $derived(name.trim().length > 0 && name.trim().length <= 120);

async function save(event: SubmitEvent): Promise<void> {
  event.preventDefault();
  if (!valid || saving) return;
  saving = true;
  failure = "";
  try {
    await sendEdit({
      revision,
      move: null,
      change: {
        action: "describe",
        project: identifierOf(project.key),
        name: name.trim(),
        colour: (colour || null) as Colour | null,
        icon: (icon || null) as never,
      },
    });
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
  <Dialog.Content class="h-fit max-h-[90vh] w-[min(560px,94vw)] overflow-y-auto p-5" aria-describedby={undefined}>
    <form onsubmit={save}>
      <Dialog.Title>Rename or restyle</Dialog.Title>
      <div class="pd-prev"><ProjectTile colour={(colour || null) as Colour | null} icon={icon || null} /><b>{name.trim() || project.name}</b></div>
      <label class="pd-l" for="project-name">Name</label>
      <input id="project-name" class="field" type="text" maxlength="120" autocomplete="off" bind:value={name} />
      <p class="pd-l">Colour</p>
      <ToggleGroup.Root type="single" value={colour} onValueChange={(value) => (colour = value)} aria-label="Colour">
        <ToggleGroup.Item value="" aria-label="No colour" class="px-2"><span class="pd-sw none"></span></ToggleGroup.Item>
        {#each colours as choice (choice)}
          <ToggleGroup.Item value={choice} aria-label="Colour {choice.slice(6)}" class="px-2"><span class="pd-sw" style:background={tintColor(colourTint(choice) ?? "neutral")}></span></ToggleGroup.Item>
        {/each}
      </ToggleGroup.Root>
      <p class="pd-l">Icon</p>
      <ToggleGroup.Root type="single" value={icon} onValueChange={(value) => (icon = value)} aria-label="Icon">
        <ToggleGroup.Item value="" aria-label="Folder (no icon)" class="px-2"><Icon icon={FolderIcon} size={18} /></ToggleGroup.Item>
        {#each topicIconNames as choice (choice)}
          <ToggleGroup.Item value={choice} aria-label={topicIcons[choice].label} class="px-2"><Icon icon={topicIcons[choice].glyph} size={18} /></ToggleGroup.Item>
        {/each}
      </ToggleGroup.Root>
      {#if failure}<p class="pd-f" role="alert">{failure}</p>{/if}
      <div class="pd-a">
        <Dialog.Close class="btn" type="button">Cancel</Dialog.Close>
        <button class="btn p" type="submit" disabled={!valid || saving}>{saving ? "Saving…" : "Save"}</button>
      </div>
    </form>
  </Dialog.Content>
</Dialog.Root>

<style>
  .pd-prev {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 14px 0 6px;
    color: var(--text-strong);
  }
  .pd-l {
    display: block;
    margin: 14px 0 6px;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: var(--weight-label);
  }
  .pd-sw {
    display: block;
    width: 18px;
    height: 18px;
    border-radius: var(--radius-tile-sm);
  }
  .pd-sw.none {
    border: var(--border-outline);
  }
  .pd-f {
    margin: 12px 0 0;
    color: var(--status-bad-text);
    font-size: 13px;
  }
  .pd-a {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 18px;
  }
</style>
