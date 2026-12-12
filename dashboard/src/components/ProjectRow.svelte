<script lang="ts">
import EyeIcon from "phosphor-svelte/lib/EyeIcon";
import EyeSlashIcon from "phosphor-svelte/lib/EyeSlashIcon";
import PushPinIcon from "phosphor-svelte/lib/PushPinIcon";
import Icon from "$lib/components/Icon.svelte";
import { Tip } from "$lib/components/ui/tooltip";
import { agoLabel, type Group } from "../lib/browse";
import type { createProjectChoices } from "../lib/projectChoices.svelte";
import type { Project } from "../lib/projects";
import { projectHref } from "../lib/route.svelte";
import ProjectTile from "./ProjectTile.svelte";

// One project on the Projects page: its tile, its name, how many chats and
// memories it holds, the machines it ran on and when it was last active,
// then pin and hide beside the link. `group` is its chats in view; a
// project with memory and no chats in view has none.
let {
  key,
  group,
  project,
  choices,
  now,
}: {
  key: string;
  group?: Group;
  project?: Project | undefined;
  choices?: ReturnType<typeof createProjectChoices>;
  now: number;
} = $props();
const name = $derived(project?.name ?? group?.name ?? key);
const chats = $derived(group?.chats.length ?? 0);
const memories = $derived(project?.records ?? 0);
const chosen = $derived(group ?? { key, folders: [] });
const pinned = $derived(choices?.isPinned(chosen) ?? false);
const hidden = $derived(choices?.isHidden(chosen) ?? false);
const count = (value: number, word: string) =>
  `${value.toLocaleString()} ${word}${value === 1 ? "" : "s"}`;
</script>

<div class="prow" class:hidden>
  <a class="prow-l" href={projectHref(key)} title={key}>
    <ProjectTile colour={project?.colour} icon={project?.icon} />
    <span class="prow-n"><b>{name}</b><span>{count(chats, "chat")} · {memories.toLocaleString()} {memories === 1 ? "memory" : "memories"}</span></span>
    <span class="prow-m">{(group?.machines ?? []).map(([machine]) => machine).join(", ")}</span>
    <span class="prow-w">{group?.latestMs === undefined ? "" : `Active ${agoLabel(group.latestMs, now)}`}</span>
  </a>
  <!-- Beside the link rather than in it: a button cannot sit inside a link. -->
  {#if choices?.editable && group}
    <span class="acts">
      {#if !hidden}<Tip text={pinned ? "Unpin" : "Pin to the top"}>{#snippet children(tip)}<button {...tip} class="pin" class:on={pinned} type="button" aria-pressed={pinned} aria-label="{pinned ? 'Unpin' : 'Pin'} {name}" onclick={() => void choices.togglePin(group)}><Icon icon={PushPinIcon} size={16} state={pinned ? "on" : "rest"} /></button>{/snippet}</Tip>{/if}
      <Tip text={hidden ? "Show in project lists again" : "Hide from project lists"}>{#snippet children(tip)}<button {...tip} class="pin" class:on={hidden} type="button" aria-pressed={hidden} aria-label="{hidden ? 'Show' : 'Hide'} {name}" onclick={() => void choices.toggleHidden(group)}>{#if hidden}<Icon icon={EyeIcon} size={16} />{:else}<Icon icon={EyeSlashIcon} size={16} />{/if}</button>{/snippet}</Tip>
    </span>
  {:else if pinned}
    <span class="acts"><Tip text="Pinned" passive>{#snippet children(tip)}<span {...tip} class="pin on" role="img" aria-label="Pinned"><Icon icon={PushPinIcon} size={16} state="on" /></span>{/snippet}</Tip></span>
  {/if}
</div>

<style>
  .prow {
    display: flex;
    align-items: center;
    min-width: 0;
    border-top: var(--border-divider);
  }
  .prow:first-child {
    border-top: 0;
  }
  .prow:hover {
    background: var(--surface-hover);
  }
  .prow.hidden .prow-l {
    opacity: 0.55;
  }
  .prow-l {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) minmax(0, 220px) 130px;
    align-items: center;
    gap: 14px;
    flex: 1;
    min-width: 0;
    padding: 12px 8px 12px 16px;
    color: var(--text-body);
  }
  .prow-l:hover {
    color: var(--text-body);
  }
  .prow-n {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .prow-n b {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-strong);
    font-size: 14.5px;
    font-weight: var(--weight-strong);
  }
  .prow-n span,
  .prow-m,
  .prow-w {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .prow-w {
    text-align: right;
  }
  .acts {
    display: flex;
    gap: 2px;
    padding-right: 10px;
  }
  .pin {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: var(--radius-pill);
    color: var(--text-muted);
  }
  button.pin:hover {
    background: var(--surface-hover);
    color: var(--text-strong);
  }
  .pin.on {
    color: var(--text-strong);
  }
  /* With a mouse, an unpinned project's pin waits until the row is pointed
     at or the button is reached by keyboard; a touch screen always shows it. */
  @media (hover: hover) and (pointer: fine) {
    .prow:not(.hidden) button.pin:not(.on) {
      opacity: 0;
    }
    .prow:hover button.pin,
    button.pin:focus-visible {
      opacity: 1;
    }
  }
  /* On a phone the machines and the time go under the name. */
  @media (max-width: 640px) {
    .prow-l {
      grid-template-columns: auto minmax(0, 1fr);
      row-gap: 2px;
    }
    .prow-m,
    .prow-w {
      grid-column: 2;
      text-align: left;
    }
  }
</style>
