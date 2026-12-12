<script module lang="ts">
import type { ProjectView } from "../lib/browse";

// Kept for the life of the page, so returning from a project keeps the view.
const view: ProjectView = $state({ find: "", agent: "", machine: "", sort: "recent" });
</script>

<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import ChatsIcon from "phosphor-svelte/lib/ChatsIcon";
import LaptopIcon from "phosphor-svelte/lib/LaptopIcon";
import MagnifyingGlassIcon from "phosphor-svelte/lib/MagnifyingGlassIcon";
import RobotIcon from "phosphor-svelte/lib/RobotIcon";
import SlidersHorizontalIcon from "phosphor-svelte/lib/SlidersHorizontalIcon";
import SortDescendingIcon from "phosphor-svelte/lib/SortDescendingIcon";
import TextAaIcon from "phosphor-svelte/lib/TextAaIcon";
import Icon from "$lib/components/Icon.svelte";
import { agents as agentInfo } from "../lib/agents";
import { isAgent } from "../lib/api";
import { arrangeProjects, groupChats } from "../lib/browse";
import { createProjectChoices, pinnedFirst, withoutHidden } from "../lib/projectChoices.svelte";
import { projectChoices, projectsOptions, unassigned } from "../lib/projects";
import { createScoped } from "../lib/scoped.svelte";
import AgentMark from "./AgentMark.svelte";
import EmptyState from "./EmptyState.svelte";
import FilterMenu from "./FilterMenu.svelte";
import MachineIcon from "./MachineIcon.svelte";
import ProjectRow from "./ProjectRow.svelte";
import QueryError from "./QueryError.svelte";
import ScopeNote from "./ScopeNote.svelte";
import Skeleton from "./Skeleton.svelte";
import UnassignedFolders from "./UnassignedFolders.svelte";

// One row per project: a renamed repository's chats, a worktree's and those
// of a folder joined to it are counted together. Folders nobody gathered
// into a project wait in one quiet line at the end.
const catalogue = createScoped();
const listing = createQuery(() => projectsOptions);
const chats = $derived(catalogue.data?.chats ?? []);
const known = $derived(new Map((listing.data?.projects ?? []).map((project) => [project.key, project])));
const groups = $derived(
  groupChats(
    chats.filter((chat) => chat.projectKey),
    (chat) => chat.projectKey,
  ),
);
const folders = $derived(groups.filter((group) => unassigned(group.key, known.get(group.key))));
const projects = $derived(groups.filter((group) => !unassigned(group.key, known.get(group.key))));
// A project the service knows that has no chats in view: memory alone.
const memoryOnly = $derived(
  (listing.data?.projects ?? []).filter(
    (project) => project.records > 0 && !groups.some((group) => group.key === project.key),
  ),
);
const choices = createProjectChoices();
let showHidden = $state(false);
const hiddenHere = $derived(projects.filter((project) => choices.isHidden(project)).length);
const shown = $derived(
  pinnedFirst(
    arrangeProjects(showHidden ? projects : withoutHidden(projects, choices.hidden), view),
    choices.pinned,
  ),
);
const agentChoices = $derived([...new Set(chats.map((chat) => chat.agent))].sort());
const machineChoices = $derived([...new Set(chats.map((chat) => chat.machine))].sort());
const narrowed = $derived(!!(view.find.trim() || view.agent || view.machine));
const chosenAgent = $derived(agentChoices.find((agent) => agent === view.agent));
const sorts = [
  { value: "recent", label: "newest" },
  { value: "chats", label: "most chats" },
  { value: "name", label: "name" },
] as const;
const now = Date.now();
</script>

<div><h1 class="h1">Projects</h1><p class="meta" role="status">{narrowed ? `${shown.length.toLocaleString()} of ${projects.length.toLocaleString()} projects` : `${projects.length.toLocaleString()} projects across ${chats.length.toLocaleString()} chats`}</p><ScopeNote scoped={catalogue.data} /></div>
<QueryError title="Couldn’t load chats" query={catalogue} />
{#if catalogue.isPending}<Skeleton rows={5} />{/if}
{#if projects.length}
  <div class="chips" role="group" aria-label="Project filters">
    <label class="find pfind"><Icon icon={MagnifyingGlassIcon} size={15} /><input type="search" aria-label="Find a project" placeholder="find a project" autocomplete="off" bind:value={view.find} /></label>
    <FilterMenu label={chosenAgent ? agentInfo[chosenAgent].name : "any agent"} active={!!view.agent} options={[{ value: "", label: "any agent" }, ...agentChoices.map((agent) => ({ value: agent, label: agentInfo[agent].name }))]} selected={[view.agent]} choose={(value) => (view.agent = value)}>
      {#snippet icon()}<Icon icon={RobotIcon} size={15} />{/snippet}
      {#snippet optionIcon(value: string)}{#if isAgent(value)}<AgentMark agent={value} size="sm" />{:else}<Icon icon={RobotIcon} size={15} />{/if}{/snippet}
    </FilterMenu>
    <FilterMenu label={view.machine || "any machine"} active={!!view.machine} options={[{ value: "", label: "any machine" }, ...machineChoices.map((machine) => ({ value: machine, label: machine }))]} selected={[view.machine]} choose={(value) => (view.machine = value)}>
      {#snippet icon()}<Icon icon={LaptopIcon} size={15} />{/snippet}
      {#snippet optionIcon(value: string)}{#if value}<MachineIcon machine={value} size={15} />{:else}<Icon icon={LaptopIcon} size={15} />{/if}{/snippet}
    </FilterMenu>
    <FilterMenu label="sort: {sorts.find((sort) => sort.value === view.sort)?.label}" options={sorts} selected={[view.sort]} choose={(value) => { const sort = sorts.find((sort) => sort.value === value); if (sort) view.sort = sort.value; }}>
      {#snippet icon()}<Icon icon={SlidersHorizontalIcon} size={15} />{/snippet}
      {#snippet optionIcon(value: string)}{#if value === "chats"}<Icon icon={ChatsIcon} size={15} />{:else if value === "name"}<Icon icon={TextAaIcon} size={15} />{:else}<Icon icon={SortDescendingIcon} size={15} />{/if}{/snippet}
    </FilterMenu>
    {#if hiddenHere}<button class="a ptext" type="button" aria-pressed={showHidden} onclick={() => (showHidden = !showHidden)}>{showHidden ? "Leave out hidden" : `Show ${hiddenHere} hidden`}</button>{/if}
    {#if narrowed}<button class="a ptext" type="button" onclick={() => { view.find = ""; view.agent = ""; view.machine = ""; }}>Show all</button>{/if}
  </div>
{/if}
{#if projects.length && !shown.length}<EmptyState card>No project matches. Change the name, agent or machine above.</EmptyState>{/if}
{#if shown.length || memoryOnly.length || folders.length}
  <div class="card pad0 list prows">
    {#each shown as group (group.key)}
      <ProjectRow key={group.key} {group} project={known.get(group.key)} {choices} {now} />
    {/each}
    {#if !narrowed}
      {#each memoryOnly as project (project.key)}<ProjectRow key={project.key} {project} {choices} {now} />{/each}
    {/if}
  </div>
  {#if folders.length && !narrowed}
    <UnassignedFolders {folders} choices={projectChoices(listing.data?.projects ?? [], projects)} revision={listing.data?.revision ?? ""} editable={listing.data?.editable ?? false} {now} />
  {/if}
{/if}

<style>
  /* The search box is shaped like the filter chips beside it. */
  :global(.chips) > .pfind {
    min-height: 32px;
    border: var(--border-outline);
    border-radius: var(--radius-5);
  }
  .ptext {
    min-height: 30px;
    padding: 0 6px;
    font-size: 13.5px;
  }
  .prows {
    border-color: var(--line-outline);
    box-shadow: var(--shadow-panel);
  }
</style>
