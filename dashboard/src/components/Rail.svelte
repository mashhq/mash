<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import logo from "../assets/ragabond/ragabond-mark-red.svg?url";
import { askForSearch } from "../lib/findField";
import { catalogOptions } from "../lib/queries";
import { router } from "../lib/route.svelte";
import RailFoot from "./RailFoot.svelte";

let { open = false, close }: { open?: boolean; close?: () => void } = $props();

const icons = import.meta.glob<string>("../assets/ragabond/icons/*.svg", {
  query: "?url",
  import: "default",
  eager: true,
});
const destinations = [
  ["overview", "Overview", "#/", "squares-four"],
  ["search", "Search", "#/search", "magnifying-glass"],
  ["chats", "Chats", "#/search", "chat"],
  ["memory", "Memory", "#/records?", "brain"],
  ["insights", "Insights", "#/insights", "chart-bar"],
  ["graph", "Graph", "#/graph", "graph"],
  ["machines", "Machines", "#/machines", "laptop"],
  ["agents", "Agents", "#/agents", "robot"],
  ["services", "Services", "#/services", "hard-drives"],
] as const;
const utilities = [
  ["console", "Tools", "#/console", "plug"],
  ["export", "Export", "#/export", "upload-simple"],
  ["settings", "Settings", "#/settings", "gear-six"],
] as const;
const catalogue = createQuery(() => catalogOptions);
const route = $derived(router.current);
const active = $derived.by(() => {
  switch (route.page) {
    case "search":
      return new URLSearchParams(route.params).get("q") ? "search" : "chats";
    case "chat":
    case "history":
    case "projects":
    case "project":
      return "chats";
    case "record":
    case "records":
    case "review":
      return "memory";
    case "agent":
      return "agents";
    case "machine":
      return "machines";
    default:
      return route.page;
  }
});
</script>

{#snippet glyph(name: string)}
  <span class="glyph" aria-hidden="true" style:--rail-glyph={'url("' + icons['../assets/ragabond/icons/' + name + '.svg'] + '")'}></span>
{/snippet}
{#snippet destination(item: (typeof destinations | typeof utilities)[number])}
  {@const [id, label, href, icon] = item}
  {@const selected = active === id}
  {#if id === "search"}
    <button class="rail-slot" type="button" aria-label={label} title={label} aria-current={selected ? "page" : undefined} aria-keyshortcuts="Control+K Meta+K" onclick={askForSearch}>{@render glyph(icon)}</button>
  {:else}
    <a class="rail-slot" {href} aria-label={label} title={label} aria-current={selected ? "page" : undefined} onclick={close}>{@render glyph(icon)}</a>
  {/if}
{/snippet}

<aside id="rail" class:open>
  <div class="rail-stack">
    <a class="rail-brand" href="#/" aria-label="Ragabond home"><img src={logo} alt="" width="32" height="32" /></a>
    <nav aria-label="Main">
      {#each destinations as item (item[0])}{@render destination(item)}{/each}
      <div class="rail-foot">
        <RailFoot unavailable={catalogue.error !== null}>
          {#each utilities as item (item[0])}{@render destination(item)}{/each}
        </RailFoot>
      </div>
    </nav>
  </div>
</aside>

<style>
  #rail {
    display: block;
    position: relative;
    inset: auto;
    transform: none;
    visibility: visible;
    max-height: none;
    z-index: auto;
    border-radius: 0;
    box-shadow: none;
    transition: none;
    user-select: none;
    width: var(--band-rail);
    flex: 0 0 var(--band-rail);
    background: var(--bg-field);
    border-inline-end: 1px solid var(--graph-divider);
  }
  .rail-stack {
    position: sticky;
    inset-block-start: 0;
    display: flex;
    flex-direction: column;
    height: 100dvh;
    padding: var(--space-16) var(--space-8) var(--space-24);
    overflow: auto;
    scrollbar-width: none;
  }
  nav, .rail-foot {
    display: flex;
    flex-direction: column;
    gap: var(--space-8);
  }
  nav {
    flex: 1;
    padding: 0;
  }
  .rail-foot {
    margin-block-start: auto;
    padding-block-start: var(--space-16);
  }
  .rail-brand, .rail-slot {
    display: grid;
    place-items: center;
    flex: none;
    width: 40px;
    height: 40px;
    color: var(--text-muted);
    border-radius: var(--radius-control);
  }
  .rail-brand {
    margin-block-end: var(--space-8);
  }
  .rail-slot:hover {
    background: var(--bg-selected);
  }
  .rail-slot[aria-current="page"] {
    background: var(--brand-red);
    color: var(--on-red);
  }
  .glyph {
    --rail-glyph: none;
    width: var(--space-20);
    height: var(--space-20);
    background: currentColor;
    mask: var(--rail-glyph) center / contain no-repeat;
  }
</style>
