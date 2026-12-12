<script lang="ts">
import CaretDownIcon from "phosphor-svelte/lib/CaretDownIcon";
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import Icon from "$lib/components/Icon.svelte";
import { agoLabel, type Group } from "../lib/browse";
import { type Choice, folderOf } from "../lib/projects";
import ProjectJoin from "./ProjectJoin.svelte";

// Folders nobody gathered into a project, as one calm line. Their chats stay
// searchable and need nothing; opened, each folder offers "Add to a project".
let {
  folders,
  choices,
  revision,
  editable,
  now,
  open = false,
}: {
  folders: readonly Group[];
  choices: readonly Choice[];
  revision: string;
  editable: boolean;
  now: number;
  open?: boolean;
} = $props();
let shown = $state(false);
$effect(() => {
  shown = open;
});
let adding = $state(false);
let folder = $state({ key: "", name: "" });
const chats = $derived(folders.reduce((sum, group) => sum + group.chats.length, 0));
const plural = (count: number, word: string) =>
  `${count.toLocaleString()} ${word}${count === 1 ? "" : "s"}`;
</script>

<section class="uf">
  <button class="uf-h" type="button" aria-expanded={shown} onclick={() => (shown = !shown)}>
    <Icon icon={shown ? CaretDownIcon : CaretRightIcon} size={14} />
    <span>{plural(folders.length, "folder")} {folders.length === 1 ? "is" : "are"} not in a project</span>
  </button>
  {#if shown}
    <p class="uf-n">{plural(chats, "chat")} ran in {folders.length === 1 ? "it" : "them"}. They stay searchable and need nothing from you.</p>
    <ul class="card pad0 uf-l">
      {#each folders as group (group.key)}
        {@const place = folderOf(group.key)}
        <li>
          <span class="uf-t"><code>{place?.path ?? group.key}</code><span>{place?.machine ?? ""} · {plural(group.chats.length, "chat")} · last used {agoLabel(group.latestMs, now)}</span></span>
          {#if editable && choices.length}<button class="btn" type="button" onclick={() => { folder = { key: group.key, name: place?.path ?? group.key }; adding = true; }}>Add to a project</button>{/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>
<ProjectJoin bind:open={adding} fixed={folder} {choices} {revision} />

<style>
  .uf {
    margin-top: 6px;
  }
  .uf-h {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-height: 36px;
    padding: 0 4px;
    color: var(--text-muted);
    font-size: 13.5px;
  }
  .uf-h:hover {
    color: var(--text-strong);
  }
  .uf-n {
    margin: 2px 0 10px 26px;
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .uf-l {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .uf-l li {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 16px;
    border-top: var(--border-divider);
  }
  .uf-l li:first-child {
    border-top: 0;
  }
  .uf-t {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .uf-t code {
    overflow-wrap: anywhere;
    color: var(--text-strong);
    font-size: 13px;
  }
  .uf-t span {
    color: var(--text-muted);
    font-size: 12px;
  }
  .uf-l .btn {
    flex: none;
  }
</style>
