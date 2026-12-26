<script lang="ts">
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import type { Snippet } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import { agoLabel } from "../lib/browse";
import { publishWords, type ServerReport, staleWords } from "../lib/serverStatus";
import { checkedTime, type Service, servicesHref } from "../lib/services.svelte";
import type { Status } from "../lib/status";
import { dependents, type MachineMap, type Place, placeHref, placeLabel } from "../lib/topology";
import ServiceStatus from "./ServiceStatus.svelte";
import { placeIcon } from "./ServicesMap.svelte";

// What a chosen place on the map is, how its last check went, what a fault
// there stops, and the controls the machine offers for it. The full page of a
// service (diagnostics, schema, log) stays one link away.
let {
  map,
  place,
  controls,
  report = { kind: "none" },
  uploads = null,
  uploadError = null,
}: {
  map: MachineMap;
  place: Place;
  controls: Snippet<[Service]>;
  report?: ServerReport;
  uploads?: Status["uploads"];
  uploadError?: string | null;
} = $props();

const Glyph = $derived(placeIcon[place.id]);
const machine = $derived(map.machine.id);
const stops = $derived(dependents(map, place.id));
const about: Record<Place["id"], string> = {
  histories:
    "The chat files your agents write. Ragabond reads them and leaves them unchanged; agent setup below shows which agents it reads.",
  indexing: "Reads agent history and durably queues it for upload to your Ragabond server.",
  search: "The search index built by your Ragabond server from its history database.",
  mcp: "Agents connected to Ragabond over MCP. Each session is the agent's own Ragabond process.",
  dashboard: "A Ragabond dashboard on this machine.",
  server: "The Ragabond server that owns the history database and search index for your machines.",
};
</script>

<aside class="card mpanel" aria-label="{place.label} details">
  <header class="mp-h">
    <span class="ico"><Icon icon={Glyph} size={18} /></span>
    <div><h2 class="h2">{place.label}</h2><p class="meta">{machine}</p></div>
    <a class="btn sm x" href={placeHref(machine)} aria-label="Close details"><Icon icon={XIcon} size={15} /></a>
  </header>
  <p>{about[place.id]}</p>
  {#if place.affectedBy}
    <p class="card tight warn">This works, but it cannot search while {placeLabel[place.affectedBy]} is down.</p>
  {/if}
  {#if stops.length}
    <div class="card tight cream">
      <strong>What this stops</strong>
      <ul>{#each stops as stopped (stopped.id)}<li>{stopped.label}: searching</li>{/each}</ul>
      <p class="meta">Chats already indexed stay in the History database.</p>
    </div>
  {/if}
  {#each place.services as service (service.id)}
    <section class="mp-s" aria-label={service.name}>
      <div class="mp-row"><strong>{service.name}</strong><ServiceStatus state={service.state} label={service.summary} /></div>
      <dl class="kvs">
        <dt>Checked</dt><dd title={checkedTime(service.checked_at)}>{agoLabel(service.checked_at * 1000, Date.now())}</dd>
        {#if service.pid}<dt>Process</dt><dd>PID {service.pid}</dd>{/if}
        {#if service.compatibility}<dt>Build</dt><dd class="mono">{service.compatibility.running_build.slice(0, 12) || "unknown"}</dd>{/if}
      </dl>
      <p class="meta">{service.control_note}</p>
      {@render controls(service)}
      <a class="a" href={servicesHref(machine, service.id)}><Icon icon={ArrowSquareOutIcon} size={13} />Full details</a>
    </section>
  {/each}
  {#if place.id === "server" && uploadError}
    <p class="card tight warn" role="alert">Upload status is unavailable. {uploadError}</p>
  {:else if place.id === "server" && uploads}
    <p class="meta" role="status">{uploads.pending_commands.toLocaleString()} pending uploads · {uploads.acknowledged.toLocaleString()} acknowledged</p>
  {/if}
  {#if place.id === "server"}
    {#if report.kind === "reported"}
      <dl class="kvs">
        <dt>Address</dt><dd><code class="i">{report.address}</code></dd>
        <dt>Group</dt><dd>{report.group}</dd>
        <dt>Server build</dt><dd class="mono">{report.build.slice(0, 12)}</dd>
      </dl>
      {#if report.restartNeeded}<p class="card tight warn" role="status">The server needs a restart before it accepts machines of this group.</p>{/if}
      <section class="mp-s" aria-label="Machines uploading here">
        <strong>Uploading here</strong>
        <ul class="mp-m">
          {#each report.machines as entry (entry.id)}
            <li>
              <span><b>{entry.id}</b>{#if entry.id === machine} <span class="meta">this machine</span>{/if}</span>
              <span class="meta">{publishWords(entry, report.now)}{#if staleWords(entry, report.now)} <span class="pill warn">{staleWords(entry, report.now)}</span>{/if}</span>
            </li>
          {/each}
        </ul>
      </section>
    {:else if report.kind === "unreachable"}
      <p class="card tight warn" role="status">{report.message}</p>
      <p class="meta">Not reported: its machines and when each last uploaded.</p>
    {:else}
      <p class="meta">Not reported here: the server's address, its machines and when each last uploaded.</p>
    {/if}
  {/if}
  {#if place.id === "search" && place.unreported}
    <p class="meta">Not reported: this server doesn't include its search index's state in its status. Updating it adds this.</p>
  {:else if place.id === "search" && place.state === "degraded"}
    <p class="meta">Until the server catches up with what these machines uploaded, searches can miss their newest chats or leave them out.</p>
  {/if}
  {#if place.id === "histories"}<a class="a" href="#/agents">Agents</a>{/if}
</aside>

<style>
  .mpanel {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .mp-h {
    display: flex;
    align-items: flex-start;
    gap: 12px;
  }
  .mp-h > div {
    flex: 1;
  }
  .mp-s {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding-top: 12px;
    border-top: var(--border-divider);
  }
  .mp-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 6px 10px;
  }
  /* A long status stays inside the panel, cut short with its words in the
     pill's title, rather than running past the screen's edge. */
  .mp-row > :global(span) {
    min-width: 0;
    max-width: 100%;
  }
  .mp-s .a {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  ul {
    margin: 6px 0;
    padding-left: 18px;
  }
  .mp-m {
    list-style: none;
    padding: 0;
  }
  .mp-m li {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 2px 10px;
    padding: 6px 0;
    border-bottom: var(--border-divider);
  }
</style>
