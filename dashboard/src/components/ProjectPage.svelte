<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import BrainIcon from "phosphor-svelte/lib/BrainIcon";
import CaretLeftIcon from "phosphor-svelte/lib/CaretLeftIcon";
import ChartBarIcon from "phosphor-svelte/lib/ChartBarIcon";
import ClockIcon from "phosphor-svelte/lib/ClockIcon";
import FolderIcon from "phosphor-svelte/lib/FolderIcon";
import LinkIcon from "phosphor-svelte/lib/LinkIcon";
import PencilSimpleIcon from "phosphor-svelte/lib/PencilSimpleIcon";
import Icon from "$lib/components/Icon.svelte";
import { agoLabel, groupChats } from "../lib/browse";
import { graphHref } from "../lib/graph";
import { homeTimeZoneOptions } from "../lib/homeTimeZone";
import { weeklyActivity } from "../lib/projectActivity";
import {
  folderOf,
  type Identifier,
  knownBy,
  lastPart,
  projectChoices,
  projectsOptions,
} from "../lib/projects";
import { stableRead } from "../lib/queries";
import { decisionOptions, decisionsByChat, recordPage } from "../lib/records";
import { recordsHref, searchHref } from "../lib/route.svelte";
import { createScoped } from "../lib/scoped.svelte";
import ChartView from "./ChartView.svelte";
import ChatRow from "./ChatRow.svelte";
import EmptyState from "./EmptyState.svelte";
import MemoryRow from "./MemoryRow.svelte";
import ProjectAliases from "./ProjectAliases.svelte";
import ProjectDescribe from "./ProjectDescribe.svelte";
import ProjectDetach from "./ProjectDetach.svelte";
import ProjectJoin from "./ProjectJoin.svelte";
import ProjectTile from "./ProjectTile.svelte";
import QueryError from "./QueryError.svelte";
import RecordMove from "./RecordMove.svelte";
import ScopeNote from "./ScopeNote.svelte";
import Skeleton from "./Skeleton.svelte";

// One project: its tile and name with what can be changed about it, then
// short samples of its chats and memory that lead to the full, filtered
// lists, its activity by week, and everything it is also known as.
let { name: asked }: { name: string } = $props();
const catalogue = createScoped();
const listing = createQuery(() => projectsOptions);
// A link from before chats were grouped by project names a folder, and
// opens the project that folder's chats are in.
const key = $derived(
  (catalogue.data?.all ?? []).find((chat) => chat.projectKey === asked || chat.project === asked)
    ?.projectKey ?? asked,
);
const chats = $derived((catalogue.data?.chats ?? []).filter((chat) => chat.projectKey === key));
const group = $derived(groupChats(chats, (chat) => chat.projectKey)[0]);
const project = $derived(listing.data?.projects.find((entry) => entry.key === key));
const name = $derived(project?.name ?? group?.name ?? lastPart(folderOf(key)?.path ?? key));
// Not found once the chats are read and the projects are read or could not
// be: a project with no chats can still hold memory.
const unknown = $derived(catalogue.data !== undefined && !listing.isPending && !group && !project);
const editable = $derived(listing.data?.editable ?? false);
const revision = $derived(listing.data?.revision ?? "");
const memory = createQuery(() => ({
  ...stableRead,
  queryKey: ["records", "project", key],
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    recordPage(new URLSearchParams({ project: key }).toString(), signal),
}));
const decisions = createQuery(() => decisionOptions);
const decided = $derived(decisionsByChat(decisions.data?.records ?? []));
const zone = createQuery(() => homeTimeZoneOptions);
const now = Date.now();
const weeks = $derived(weeklyActivity(chats, now, zone.data));
const known = $derived(knownBy(key, project, group));
const others = $derived(
  projectChoices(
    listing.data?.projects ?? [],
    groupChats(catalogue.data?.chats ?? [], (chat) => chat.projectKey),
    [key],
  ),
);
const aliases = $derived((project?.aliases ?? []).map((alias) => alias.identifier));
let describing = $state(false);
let merging = $state(false);
let moving = $state(false);
let detaching = $state(false);
let detachable = $state<readonly Identifier[]>([]);
const memories = $derived(project?.records ?? memory.data?.records.length ?? 0);
const count = (value: number, word: string, many = `${word}s`) =>
  `${value.toLocaleString()} ${value === 1 ? word : many}`;
function detach(choices: readonly Identifier[]): void {
  detachable = choices;
  detaching = true;
}
</script>

<a class="back" href="#/projects" aria-label="Back to projects"><Icon icon={CaretLeftIcon} size={15} />Projects</a>
{#if unknown}
  <EmptyState card title="Project not found" heading="h1">
    No chat or memory belongs to <code style:overflow-wrap="anywhere">{asked}</code>.
    {#snippet action()}<a class="btn p" href="#/projects"><Icon icon={FolderIcon} size={15} state="strong" />All projects</a>{/snippet}
  </EmptyState>
{:else}
  <div class="pp-h">
    <ProjectTile colour={project?.colour} icon={project?.icon} size="large" />
    <div class="pp-t">
      <h1 class="h1">{name}</h1>
      <p class="meta">{count(chats.length, "chat")} · {count(memories, "memory", "memories")}{#if group}{" · "}{group.machines.map(([machine]) => machine).join(", ")}{" · "}active {agoLabel(group.latestMs, now)}{/if}{" · "}<a class="a" href={graphHref({ kind: "project", scope: "", key })}>Explore links</a></p>
      <p class="meta"><code class="pp-k">{key}</code></p>
      {#if catalogue.data}<ScopeNote scoped={catalogue.data} />{/if}
    </div>
    {#if editable && listing.data}
      <div class="pp-a">
        <button class="btn" type="button" onclick={() => (describing = true)}><Icon icon={PencilSimpleIcon} size={15} />Rename or restyle</button>
        {#if others.length}<button class="btn" type="button" onclick={() => (merging = true)}><Icon icon={LinkIcon} size={15} />Merge</button>{/if}
        {#if aliases.length}<button class="btn" type="button" onclick={() => detach(aliases)}>Detach</button>{/if}
      </div>
    {/if}
  </div>
  <QueryError title="Couldn’t load chats" query={catalogue} />
  {#if catalogue.isPending}<Skeleton rows={4} />{/if}
  <div class="pp-s">
    <section class="sec">
      <div class="hd"><h2 class="h2"><Icon icon={ClockIcon} size={15} />Chats</h2>{#if chats.length}<a class="a pp-all" href={searchHref({ project: key })}>All {chats.length.toLocaleString()}</a>{/if}</div>
      {#if chats.length}
        <div class="card pad0 list">{#each chats.slice(0, 5) as chat (chat.machine + chat.id)}<ChatRow {chat} decisions={decided.get(chat.id) ?? 0} />{/each}</div>
      {:else if catalogue.data}<p class="meta">No chats in view.</p>{/if}
    </section>
    <section class="sec">
      <div class="hd"><h2 class="h2"><Icon icon={BrainIcon} size={15} />Memory</h2>
        <span class="pp-r">
          {#if editable && memories && listing.data}<button class="a pp-all" type="button" onclick={() => (moving = true)}>Move memories</button>{/if}
          {#if memories}<a class="a pp-all" href={recordsHref(new URLSearchParams({ project: key }))}>All {memories.toLocaleString()}</a>{/if}
        </span>
      </div>
      <QueryError title="Couldn’t load memory" query={memory} />
      {#if memory.data?.records.length}
        <div class="card pad0 list">{#each memory.data.records.slice(0, 4) as record (record.node + record.id)}<MemoryRow {record} back={recordsHref(new URLSearchParams({ project: key }))} />{/each}</div>
      {:else if memory.data}<p class="meta">No memory saved here yet.</p>{/if}
    </section>
    <section class="sec">
      <div class="hd"><h2 class="h2"><Icon icon={ChartBarIcon} size={15} />Activity</h2></div>
      <div class="card pp-c">
        <p class="meta">Chats by the week they were last active, over twelve weeks, in your home time zone.</p>
        <ChartView kind="bar" title="Chats by the week they were last active" points={weeks.map((week, row) => ({ label: week.label, series: "chats", value: week.chats, row }))} valueTitle="Chats" integer showLegend={false} height={200} />
      </div>
    </section>
    <section class="sec">
      <div class="hd"><h2 class="h2"><Icon icon={LinkIcon} size={15} />Also known as</h2></div>
      <ProjectAliases {name} groups={known} {...editable && listing.data ? { detach: (identifier: Identifier) => detach([identifier]) } : {}} />
    </section>
  </div>
  {#if listing.data}
    <ProjectDescribe bind:open={describing} project={{ key, name, colour: project?.colour ?? null, icon: project?.icon ?? null }} {revision} />
    <ProjectJoin bind:open={merging} fixed={{ key, name }} into choices={others} {revision} />
    <ProjectDetach bind:open={detaching} {name} choices={detachable} {revision} />
    <RecordMove bind:open={moving} from={{ key, name }} choices={others} {revision} />
  {/if}
{/if}

<style>
  .pp-h {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: 16px;
  }
  .pp-t {
    flex: 1;
    min-width: min(260px, 100%);
  }
  .pp-t .meta {
    margin: 4px 0 0;
  }
  .pp-k {
    font: 12px var(--type-mono);
    overflow-wrap: anywhere;
  }
  .pp-a {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .pp-s {
    display: flex;
    flex-direction: column;
    gap: 22px;
    margin-top: 22px;
  }
  .pp-r {
    display: inline-flex;
    gap: 14px;
  }
  .pp-all {
    font-size: 12.5px;
  }
  .pp-c {
    padding: 16px 18px 8px;
  }
  .pp-c .meta {
    margin: 0 0 8px;
  }
</style>
