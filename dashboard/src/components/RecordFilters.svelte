<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import CircleDashedIcon from "phosphor-svelte/lib/CircleDashedIcon";
import ClockCounterClockwiseIcon from "phosphor-svelte/lib/ClockCounterClockwiseIcon";
import ListChecksIcon from "phosphor-svelte/lib/ListChecksIcon";
import MagnifyingGlassIcon from "phosphor-svelte/lib/MagnifyingGlassIcon";
import RobotIcon from "phosphor-svelte/lib/RobotIcon";
import SealCheckIcon from "phosphor-svelte/lib/SealCheckIcon";
import { untrack } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import { agentInfo, agents } from "../lib/agents";
import { homeTimeZoneOptions } from "../lib/homeTimeZone";
import { navigate } from "../lib/navigation";
import { label, states } from "../lib/records";
import { recordsHref } from "../lib/route.svelte";
import type { Agent } from "../lib/types";
import { dayLabel, monthEnds } from "../lib/validity";
import AgentMark from "./AgentMark.svelte";
import FilterMenu from "./FilterMenu.svelte";

// The memory page's filters: words in the statement, status, review, the
// agent whose chat a memory came from, and the day to show memory as it stood
// on. The chips are a draft until the form is submitted; the kind, the
// chat and the project in the address are kept.
let { params }: { params: string } = $props();
const initial = untrack(() => new URLSearchParams(params));
const was = (name: string) => initial.get(name) ?? "";
let query = $state(was("q"));
let lifecycle = $state(was("state"));
let review = $state(was("review"));
let agent = $state(was("agent"));
let asOf = $state(was("as_of"));

const now = Date.now();
const zone = createQuery(() => homeTimeZoneOptions);
const isAgent = (value: string): value is Agent => value in agents;
const day = (at: string) => dayLabel(Number(at), zone.data);
// Month ends in the home time zone, and the day a link named if it is another.
const days = $derived.by(() => {
  const ends = zone.isPending ? [] : monthEnds(now, 6, zone.data).map(String);
  const named = [asOf, was("as_of")].filter((at) => at && !ends.includes(at));
  return [...new Set([...named, ...ends])].sort((a, b) => Number(b) - Number(a));
});
const dirty = $derived(
  query.trim() !== was("q") ||
    lifecycle !== was("state") ||
    review !== was("review") ||
    agent !== was("agent") ||
    asOf !== was("as_of"),
);
function submit(event: SubmitEvent): void {
  event.preventDefault();
  const next = new URLSearchParams();
  if (query.trim()) next.set("q", query.trim());
  for (const kept of ["kind", "chat", "project"]) if (was(kept)) next.set(kept, was(kept));
  // A day in the past shows what held then, whatever became of it since.
  if (lifecycle && !asOf) next.set("state", lifecycle);
  if (review) next.set("review", review);
  if (agent) next.set("agent", agent);
  if (asOf) next.set("as_of", asOf);
  navigate(recordsHref(next));
}
</script>

<form onsubmit={submit} class="mem-f" aria-label="Memory filters">
  <label class="find mem-q"><Icon icon={MagnifyingGlassIcon} size={15} /><span class="sr-only">Search statements</span><input id="memory-q" type="search" bind:value={query} placeholder="Find a statement" /></label>
  {#if !asOf}
    <FilterMenu label={lifecycle ? label(lifecycle).toLowerCase() : "any status"} active={!!lifecycle} draft={lifecycle !== was("state")} options={[{ value: "", label: "any status" }, ...states.map((value) => ({ value, label: label(value).toLowerCase() }))]} selected={[lifecycle]} choose={(value) => (lifecycle = value)}>
      {#snippet icon()}<Icon icon={ListChecksIcon} size={15} />{/snippet}
    </FilterMenu>
  {/if}
  <FilterMenu label={review || "any review"} active={!!review} draft={review !== was("review")} options={[{ value: "", label: "any review" }, { value: "established", label: "established" }, { value: "candidate", label: "candidate (unconfirmed)" }]} selected={[review]} choose={(value) => (review = value)}>
    {#snippet icon()}<Icon icon={SealCheckIcon} size={15} />{/snippet}
    {#snippet optionIcon(value: string)}{#if value === "candidate"}<Icon icon={CircleDashedIcon} size={15} />{:else}<Icon icon={SealCheckIcon} size={15} />{/if}{/snippet}
  </FilterMenu>
  <FilterMenu label={isAgent(agent) ? agentInfo(agent).name : "any agent"} active={!!agent} draft={agent !== was("agent")} options={[{ value: "", label: "any agent" }, ...Object.entries(agents).map(([value, info]) => ({ value, label: info.name }))]} selected={[agent]} choose={(value) => (agent = value)}>
    {#snippet icon()}{#if isAgent(agent)}<AgentMark {agent} size="sm" />{:else}<Icon icon={RobotIcon} size={15} />{/if}{/snippet}
    {#snippet optionIcon(value: string)}{#if isAgent(value)}<AgentMark agent={value} size="sm" />{:else}<Icon icon={RobotIcon} size={15} />{/if}{/snippet}
  </FilterMenu>
  <FilterMenu label={asOf ? `as it stood on ${day(asOf)}` : "as it stands today"} active={!!asOf} draft={asOf !== was("as_of")} options={[{ value: "", label: "as it stands today" }, ...days.map((value) => ({ value, label: day(value) }))]} selected={[asOf]} choose={(value) => (asOf = value)}>
    {#snippet icon()}<Icon icon={ClockCounterClockwiseIcon} size={15} />{/snippet}
  </FilterMenu>
  {#if dirty}<button class="a" id="applyf" type="submit" style:min-height="30px" style:padding="0 6px" style:font-size="12.5px">Apply filters</button>{/if}
  {#if was("as_of")}<p class="meta mem-n" role="note">Showing what held on {day(was("as_of"))}, including memory replaced or withdrawn since.</p>{/if}
</form>

<style>
  .mem-f {
    display: flex;
    flex: 1 1 320px;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .mem-q {
    flex: 1 1 200px;
    min-height: 34px;
    border: var(--border-outline);
    border-radius: var(--radius-5);
  }
  .mem-n {
    flex-basis: 100%;
  }
  @container (max-width: 600px) {
    .mem-f,
    .mem-q {
      flex-basis: 100%;
    }
  }
</style>
