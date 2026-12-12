<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import CaretDownIcon from "phosphor-svelte/lib/CaretDownIcon";
import CheckIcon from "phosphor-svelte/lib/CheckIcon";
import GlobeIcon from "phosphor-svelte/lib/GlobeIcon";
import Icon from "$lib/components/Icon.svelte";
import * as DropdownMenu from "$lib/components/ui/dropdown-menu";
import { groupChats } from "../lib/browse";
import { catalogOptions } from "../lib/queries";
import {
  type Scope,
  sameScope,
  scope,
  scopeName,
  scopeSentence,
  scopeText,
} from "../lib/scope.svelte";
import { createScoped } from "../lib/scoped.svelte";
import MachineIcon from "./MachineIcon.svelte";

let { place }: { place: "bar" | "sheet" } = $props();
const whole = createQuery(() => catalogOptions);
const scoped = createScoped();
let open = $state(false);
const current = $derived(scoped.data?.scope);
const machines = $derived.by(() => {
  const grouped = groupChats(whole.data?.chats ?? [], (chat) => chat.machine);
  const own = whole.data?.localNode;
  if (own && !grouped.some((machine) => machine.key === own))
    grouped.push({
      key: own,
      chats: [],
      latestMs: undefined,
      agents: [],
      machines: [],
      projects: [],
      projectNames: new Map(),
      folders: [],
      name: own,
    });
  return grouped;
});
const name = $derived(current ? scopeName(current) : "Loading machines…");
const row =
  "gap-2.5 rounded-(--radius-tile) px-2.5 py-[9px] text-[length:inherit] [font-weight:inherit]";
const on = (candidate: Scope) => current !== undefined && sameScope(candidate, current);
function choose(next: Scope): void {
  scope.choose(next);
  open = false;
}
</script>

<div class="vw vw-{place}">
  <span class="vw-l" class:sr-only={place === "bar"} id="viewing-label-{place}">Viewing</span>
  <DropdownMenu.Root bind:open>
    <DropdownMenu.Trigger class="vw-b" aria-describedby="viewing-label-{place}">
      {#if current?.kind === "node"}<MachineIcon machine={current.node} size={15} />{:else}<Icon icon={GlobeIcon} size={15} />{/if}
      <span class="vw-n" title={name}>{name}</span>
      <Icon icon={CaretDownIcon} size={14} class="vw-c" />
    </DropdownMenu.Trigger>
    {#if current}
      <DropdownMenu.ContentStatic class="vw-m" aria-label="Show history from">
        <p class="vw-d">{scopeSentence(current)}</p>
        <DropdownMenu.RadioGroup value={scopeText(current)}>
          <DropdownMenu.RadioItem class={row} value="all" onSelect={() => choose({ kind: "all" })}>
            <span class="vw-i"><Icon icon={on({ kind: "all" }) ? CheckIcon : GlobeIcon} size={14} /></span>
            <span class="vw-t"><b>All machines</b></span>
            <span class="vw-k">{(whole.data?.chats.length ?? 0).toLocaleString()}</span>
          </DropdownMenu.RadioItem>
          {#each machines as machine (machine.key)}
            {@const candidate = { kind: "node", node: machine.key } as const}
            <DropdownMenu.RadioItem class={row} value={scopeText(candidate)} onSelect={() => choose(candidate)}>
              <span class="vw-i">{#if on(candidate)}<Icon icon={CheckIcon} size={14} />{:else}<MachineIcon machine={machine.key} size={14} />{/if}</span>
              <span class="vw-t"><b>{machine.key}</b>{#if machine.key === whole.data?.localNode}<span class="pill vw-p">this machine</span>{/if}</span>
              <span class="vw-k">{machine.chats.length.toLocaleString()}</span>
            </DropdownMenu.RadioItem>
          {/each}
        </DropdownMenu.RadioGroup>
      </DropdownMenu.ContentStatic>
    {/if}
  </DropdownMenu.Root>
</div>

<style>
  .vw {
    position: relative;
  }
  /* In the sheet the label sits inside the field, before the name. */
  .vw-l {
    flex: none;
    color: var(--text-muted);
    font-size: 13px;
  }
  .vw.vw-sheet .vw-l {
    position: absolute;
    top: 0;
    left: 12px;
    height: 44px;
    display: flex;
    align-items: center;
    pointer-events: none;
  }
  .vw :global(.vw-b) {
    display: flex;
    align-items: center;
    gap: 7px;
    border-radius: var(--radius-5);
    color: var(--text-body);
    font-size: 13px;
    font-weight: var(--weight-label);
    text-align: left;
  }
  .vw.vw-bar :global(.vw-b) {
    height: 30px;
    max-width: 260px;
    padding: 0 10px;
  }
  .vw.vw-bar :global(.vw-b:hover),
  .vw.vw-bar :global(.vw-b[aria-expanded="true"]) {
    background: var(--surface-hover);
    color: var(--text-strong);
  }
  .vw.vw-sheet :global(.vw-b) {
    width: 100%;
    min-height: 44px;
    padding: 0 12px 0 72px;
    border: var(--border-outline);
    border-radius: var(--radius-box);
    background: var(--surface-raised);
    box-shadow: var(--shadow-pick);
    color: var(--text-strong);
    font-size: 14px;
  }
  .vw-n {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .vw-p {
    flex: none;
    height: 20px;
    padding: 0 7px;
    font-size: 11px;
  }
  .vw :global(.vw-b) :global(.vw-c) {
    flex: none;
    color: var(--text-muted);
  }
  .vw :global(.vw-b[aria-expanded="true"] .vw-c) {
    transform: rotate(180deg);
  }
  /* The menu drops below the button: under the bar's right edge, or as wide
     as the sheet's field. */
  .vw :global(.vw-m) {
    position: absolute;
    z-index: 30;
    top: calc(100% + 6px);
    right: 0;
    width: 320px;
    max-width: calc(100vw - 32px);
    max-height: min(560px, 70vh);
    overflow-y: auto;
    padding: 6px;
    border: var(--border-outline);
    border-radius: var(--radius-box);
    background: var(--surface-raised);
    /* The page behind the open menu dims; the button stays bright above. */
    box-shadow:
      var(--shadow-float),
      0 0 0 100vmax var(--scrim);
  }
  .vw:has(:global(.vw-m)) > :global(.vw-b) {
    position: relative;
    z-index: 31;
  }
  .vw.vw-bar:has(:global(.vw-m)) > :global(.vw-b) {
    background: var(--surface-raised);
  }
  .vw.vw-sheet :global(.vw-m) {
    left: 0;
    width: auto;
    max-width: none;
  }
  .vw-i {
    flex: none;
    display: inline-flex;
  }
  .vw-t {
    display: flex;
    flex: 1;
    min-width: 0;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 8px;
  }
  /* A long name keeps its words whole; a pill beside it moves to the next line. */
  .vw-t b {
    font-size: 13.5px;
    overflow-wrap: break-word;
  }
  .vw-k {
    flex: none;
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .vw-d {
    margin: 4px 10px 8px;
    padding-bottom: 10px;
    border-bottom: var(--border-divider);
    color: var(--text-muted);
    font-size: 12.5px;
    line-height: 1.45;
  }
</style>
