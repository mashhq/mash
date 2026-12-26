<script lang="ts">
import { QueryClient, QueryClientProvider } from "@tanstack/svelte-query";
import { tick } from "svelte";
import { MediaQuery } from "svelte/reactivity";
import Icon from "$lib/components/Icon.svelte";
import AgentMark from "./components/AgentMark.svelte";
import BrowseDetail from "./components/BrowseDetail.svelte";
import BrowseTiles from "./components/BrowseTiles.svelte";
import ChatTracePage from "./components/ChatTracePage.svelte";
import Console from "./components/Console.svelte";
import ContextMenu from "./components/ContextMenu.svelte";
import GraphExplorer from "./components/GraphExplorer.svelte";
import History from "./components/History.svelte";
import Insights from "./components/Insights.svelte";
import MachineExtras from "./components/MachineExtras.svelte";
import MachineFilter from "./components/MachineFilter.svelte";
import MachineIcon from "./components/MachineIcon.svelte";
import Mashy from "./components/Mashy.svelte";
import Missing from "./components/Missing.svelte";
import Overview from "./components/Overview.svelte";
import ProjectPage from "./components/ProjectPage.svelte";
import Projects from "./components/Projects.svelte";
import QuickSearch from "./components/QuickSearch.svelte";
import Rail from "./components/Rail.svelte";
import RecordsView from "./components/RecordsView.svelte";
import RecordView from "./components/RecordView.svelte";
import ReferencePage from "./components/ReferencePage.svelte";
import ReviewQueue from "./components/ReviewQueue.svelte";
import Search from "./components/Search.svelte";
import ServicesView from "./components/ServicesView.svelte";
import Settings from "./components/Settings.svelte";
import Setup from "./components/Setup.svelte";
import SignIn from "./components/SignIn.svelte";
import TopSearch from "./components/TopSearch.svelte";
import TranscriptView from "./components/TranscriptView.svelte";
import Transfer from "./components/Transfer.svelte";
import UpdateBanner from "./components/UpdateBanner.svelte";
import { agentInfo, agents } from "./lib/agents";
import { isAgent } from "./lib/api";
import { appUpdate } from "./lib/appUpdate.svelte";
import { FIND_EVENT } from "./lib/findField";
import { connect, onChange, throttle } from "./lib/live";
import { catalogOptions, stableRead } from "./lib/queries";
import { router } from "./lib/route.svelte";
import { check, gate, open } from "./lib/session.svelte";
import { firstRunOptions, opensOnSetup } from "./lib/setup";
import { shell } from "./lib/shell";

const client = new QueryClient({ defaultOptions: { queries: stableRead } });
// Nothing is read until the dashboard has said whether it wants a sign-in.
void check();
function signedIn(): void {
  // Answers refused before the sign-in must not be shown as failures after it.
  client.clear();
  open();
}
// One stream per tab says when the index changed. Chat lists follow it,
// at most once every few seconds while indexing is busy.
$effect(() => {
  if (gate.value !== "open") return;
  const refresh = throttle(
    () => void client.invalidateQueries({ queryKey: catalogOptions.queryKey }),
    5000,
  );
  // Lists of memories follow too. A memory search keeps its results, like
  // any submitted search, and an open record is reread only on request.
  const memories = throttle(
    () =>
      void client.invalidateQueries({
        predicate: ({ queryKey: [kind, params] }) =>
          kind === "chat-memory" ||
          kind === "record-queue" ||
          (kind === "records" &&
            typeof params === "string" &&
            !new URLSearchParams(params).has("q")),
      }),
    5000,
  );
  const off = onChange((change) => {
    // Analytical results may contain excerpts from removed source history.
    client.removeQueries({ queryKey: ["insights", "query"], type: "inactive" });
    client.removeQueries({ queryKey: ["insights", "evidence"], type: "inactive" });
    client.removeQueries({ queryKey: ["insights", "reports"], type: "inactive" });
    client.removeQueries({ queryKey: ["insights", "usage"], type: "inactive" });
    client.removeQueries({ queryKey: ["insights", "reflection"], type: "inactive" });
    refresh();
    if (change.all || change.records) memories();
  });
  // A stream refused because the session ended should bring up the sign-in.
  const stop = connect(() => void check());
  return () => {
    stop();
    off();
    refresh.cancel();
    memories.cancel();
  };
});
// The desktop app says when a newer Mash exists; a browser has no app to ask.
$effect(() => appUpdate.watch());
const route = $derived(router.current);
const memoryView = $derived(
  route.page === "chat" &&
    new URLSearchParams(location.hash.split("?")[1]).get("view") === "memory",
);
// A machine that has not been set up opens on setup, once per visit.
$effect(() => {
  if (gate.value !== "open") return;
  let current = true;
  client
    .fetchQuery(firstRunOptions)
    .then((setup) => {
      if (current && opensOnSetup(setup, router.current.page)) location.hash = "#/setup";
    })
    .catch(() => {
      // A dashboard that cannot describe setup simply opens as usual.
    });
  return () => {
    current = false;
  };
});
// Keep the submitted search mounted while a chat is open, so going back
// returns to the same results.
let searchParams = $state<string | null>(null);
$effect(() => {
  if (route.page === "search") searchParams = route.params;
});
// The quick panel draws in the system's look; the rest in the theme's.
$effect(() => {
  if (route.page === "quick") document.documentElement.dataset.surface = "native";
  else delete document.documentElement.dataset.surface;
});
// A detail page reads best at a narrower measure than a list or a table.
const narrow = $derived(
  route.page === "record" ||
    route.page === "review" ||
    (route.page === "services" && new URLSearchParams(route.params).has("service")),
);
let palette = $state<HTMLDialogElement>();
let shown = $state(false);
let paletteClosing = $state(false);
const reducePaletteMotion = new MediaQuery("(prefers-reduced-motion: reduce)");
const modifier = /Mac|iPhone|iPad/.test(globalThis.navigator?.platform ?? "") ? "⌘" : "Ctrl";
async function showSearch(): Promise<void> {
  const dialog = palette;
  if (!dialog || dialog.open) return;
  shown = true;
  await tick();
  if (dialog !== palette || dialog.open) return;
  dialog.showModal();
  const field = dialog.querySelector("input");
  field?.focus();
  field?.select();
}
function dismissSearch(): void {
  if (!palette?.open) return;
  if (reducePaletteMotion.current) {
    finishSearchDismissal();
  } else {
    paletteClosing = true;
  }
}
function finishSearchDismissal(): void {
  palette?.close();
  paletteClosing = false;
}
$effect(() => {
  if (reducePaletteMotion.current && paletteClosing) finishSearchDismissal();
});
$effect(() => {
  const closeOnNavigation = route;
  if (closeOnNavigation) dismissSearch();
});
$effect(() => {
  const listener = () => void showSearch();
  addEventListener(FIND_EVENT, listener);
  return () => removeEventListener(FIND_EVENT, listener);
});
function searchShortcut(event: KeyboardEvent): void {
  if (
    event.key.toLowerCase() !== "k" ||
    !(event.metaKey || event.ctrlKey) ||
    event.altKey ||
    event.shiftKey ||
    !palette
  )
    return;
  event.preventDefault();
  void showSearch();
}
// The skip link lands on the page's content, past the rail.
function skip(event: MouseEvent): void {
  event.preventDefault();
  document.getElementById("main")?.focus();
}
</script>

<svelte:window onkeydown={searchShortcut} />
{#if gate.value === "locked"}
  <SignIn done={signedIn} />
{:else if gate.value === "open"}
<QueryClientProvider {client}>
  {#if route.page === "setup"}
    <!-- Setup is a screen of its own: before it, the rail and search lead nowhere. -->
    <Setup />
  {:else if route.page === "quick"}
    <!-- The desktop app's menu bar panel: search alone, in the system's look. -->
    <QuickSearch />
  {:else}
  <a class="skip" href="#main" onclick={skip}>Skip to content</a>
  {#if appUpdate.offer}<UpdateBanner offer={appUpdate.offer} oninstall={() => void appUpdate.install()} onlater={() => void appUpdate.later()} />{/if}
  <ContextMenu />
  <dialog
    class="search-palette"
    class:closing={paletteClosing}
    aria-label="Search"
    bind:this={palette}
    onclick={(event) => { if (event.target === event.currentTarget) dismissSearch(); }}
    oncancel={(event) => { event.preventDefault(); dismissSearch(); }}
    onanimationend={(event) => {
      if (event.target === event.currentTarget && event.animationName === "ragabond-palette-exit") {
        finishSearchDismissal();
      }
    }}
  >
    {#if shown}<TopSearch {modifier} onsubmit={dismissSearch} />{/if}
  </dialog>
  <div id="frame">
  {#if shell !== "browser"}<div class="rail-drag" data-tauri-drag-region aria-hidden="true"></div>{/if}
  <Rail />
  <div id="col">
    {#if route.page !== "overview" && route.page !== "search" && route.page !== "graph" && (route.page !== "chat" || route.trace)}
      <div class="context-scope"><MachineFilter place="bar" /></div>
    {/if}
    <main id="main" class:narrow={narrow} tabindex="-1">
      {#if searchParams !== null}
        <div class="stack" hidden={route.page !== "search"}>
          {#key searchParams}<Search params={searchParams} />{/key}
        </div>
      {/if}
      {#if route.page === "overview"}
        <Overview />
      {:else if route.page === "graph"}
        <GraphExplorer params={route.params} />
      {:else if route.page === "insights"}
        <Insights params={route.params} />
      {:else if route.page === "search"}
        <!-- Rendered above so it survives opening a chat. -->
      {:else if route.page === "history"}
        <History />
      {:else if route.page === "export"}
        <Transfer params={route.params} />
      {:else if route.page === "projects"}
        <Projects />
      {:else if route.page === "project"}
        {#key route.name}
          <ProjectPage name={route.name} />
        {/key}
      {:else if route.page === "agents"}
        <BrowseTiles field="agent" />
      {:else if route.page === "agent"}
        {@const agent = route.agent}
        {#if isAgent(agent)}
          {#key agent}
            <BrowseDetail field="agent" value={agent} title={agentInfo(agent).name} back={{ href: "#/agents", label: "agents" }}>
              {#snippet icon()}<AgentMark {agent} size="lg" />{/snippet}
            </BrowseDetail>
          {/key}
        {:else}
          <Missing />
        {/if}
      {:else if route.page === "machines"}
        <BrowseTiles field="machine" />
      {:else if route.page === "machine"}
        {@const id = route.id}
        {#key id}
          <BrowseDetail field="machine" value={id} title={id} back={{ href: "#/machines", label: "machines" }}>
            {#snippet icon()}<span class="ico lg machines"><MachineIcon machine={id} /></span>{/snippet}
            {#snippet extra()}<MachineExtras machineId={id} />{/snippet}
          </BrowseDetail>
        {/key}
      {:else if route.page === "services"}
        <ServicesView params={route.params} />
      {:else if route.page === "console"}
        <Console />
      {:else if route.page === "settings"}
        <Settings />
      {:else if route.page === "records"}
        {#key route.params}<RecordsView params={route.params} />{/key}
      {:else if route.page === "review"}
        <ReviewQueue />
      {:else if route.page === "record"}
        {#key JSON.stringify([route.id, route.node])}<RecordView id={route.id} node={route.node} back={route.back} />{/key}
      {:else if route.page === "reference"}
        {#key JSON.stringify([route.kind, route.key, route.repository])}<ReferencePage kind={route.kind} referenceKey={route.key} repository={route.repository} />{/key}
      {:else if route.page === "chat"}
        {#if route.trace}<ChatTracePage id={route.id} node={route.node} messageId={route.message} />
        {:else}<TranscriptView id={route.id} node={route.node} messageId={route.message} {memoryView} />{/if}
      {:else}
        <Missing />
      {/if}
    </main>
  </div>
  <div class="mashy-host"><Mashy /></div>
  </div>
  {/if}
</QueryClientProvider>
{/if}


<style>
  #frame { position: relative; background: var(--bg-field); overflow: clip; }
  .rail-drag { position: fixed; inset: 0 auto auto 0; width: var(--band-rail); height: var(--space-16); z-index: 1; }
  .context-scope { width: var(--band-context); max-width: 100%; padding: var(--space-8) var(--space-16); }
  #frame > #col { flex: 1 1 var(--band-context); }
  @container (min-width: 800px) {
    #frame:has(> .mashy-host > :global(#mashy:not([hidden]))) :global(.mem-p) { display: block; }
  }
  .search-palette {
    position: fixed;
    inset: min(14dvh, 120px) 0 auto;
    width: min(560px, calc(100vw - var(--space-32)));
    max-width: none;
    overflow: visible;
    margin-inline: auto;
    padding: var(--space-8);
    border: 0;
    border-radius: var(--radius-palette);
    background: var(--bg-selected);
    color: var(--text-body);
  }
  .search-palette[open] {
    animation: palette-enter var(--motion-medium) var(--ease-decelerate-in);
  }
  .search-palette::backdrop {
    background: color-mix(in srgb, var(--bg-field) 64%, transparent);
  }
  .search-palette[open]::backdrop {
    animation: scrim-enter var(--motion-medium) var(--ease-decelerate-in);
  }
  .search-palette :global(.search) {
    display: block;
    width: 100%;
  }
  .search-palette :global(.drop) {
    box-shadow: none;
  }
  .search-palette :global(.drop .opt:has(.mark)) {
    position: relative;
    height: 36px;
    border-radius: var(--radius-control);
    font: var(--type-list);
  }
  .search-palette :global(.drop .opt:has(.mark) small) {
    display: none;
  }
  .search-palette :global(.drop:not(:has(.opt:focus)) .opt:has(.mark):first-of-type),
  .search-palette :global(.drop .opt:has(.mark):focus-visible) {
    background: var(--graph-divider);
  }
  .search-palette :global(.drop:not(:has(.opt:focus)) .opt:has(.mark):first-of-type)::before,
  .search-palette :global(.drop .opt:has(.mark):focus-visible)::before {
    content: "";
    position: absolute;
    inset: var(--space-8) auto auto 0;
    width: 2px;
    height: var(--space-20);
    background: var(--brand-red);
  }
  @keyframes palette-enter { from { opacity: 0; transform: scale(0.98); } }
  @keyframes scrim-enter { from { opacity: 0; } }
  @media (prefers-reduced-motion: reduce) {
    .search-palette[open], .search-palette[open]::backdrop {
      animation: scrim-enter var(--motion-short) var(--ease-decelerate-in);
    }
  }
  .search-palette[open].closing, .search-palette[open].closing::backdrop {
    animation: ragabond-palette-exit var(--motion-short) var(--ease-accelerate-out) both;
  }
  /* The dialog's animationend handler uses this name. */
  @keyframes -global-ragabond-palette-exit { to { opacity: 0; } }
</style>
