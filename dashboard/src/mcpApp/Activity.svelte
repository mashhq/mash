<script lang="ts">
import { onMount } from "svelte";
import ChartView from "../components/ChartView.svelte";
import {
  type ActivityChart,
  type Chat,
  chartResult,
  dayLabel,
  dayMs,
  detailResult,
  readScope,
  type Scope,
} from "./activity";
import { connect, record } from "./bridge";

let chart = $state.raw<ActivityChart>();
let scope = $state.raw<Scope>();
let details = $state.raw<readonly Chat[]>([]);
let status = $state("Waiting for Mash Insights…");
let detailHeading = $state("");
let detailStatus = $state("");
let selected = $state("");
let loading = $state(false);
let canCall = $state(false);
let detailInput = false;
let bridge: ReturnType<typeof connect> | undefined;
const canPick = $derived(canCall && scope !== undefined);

function showDetails(result: unknown) {
  const { chats, warnings } = detailResult(result);
  details = chats;
  detailStatus = warnings.join(" ") || (chats.length ? "" : "No chats in this range.");
}

function message(error: unknown) {
  return error instanceof Error ? error.message : "Mash could not return these results.";
}

onMount(() => {
  bridge = connect({
    ready: (supported) => {
      canCall = supported;
    },
    input: (args) => {
      scope = readScope(args);
      detailInput = record(args)?.detail === true;
    },
    result: (result) => {
      chart = undefined;
      selected = "";
      detailHeading = "";
      details = [];
      try {
        if (detailInput) {
          detailHeading = "Chats in the selected range (UTC)";
          showDetails(result);
        } else {
          chart = chartResult(result, scope);
        }
        status = "";
      } catch (error) {
        status = message(error);
      }
    },
    error: (error) => {
      status = error;
    },
  });
  return () => bridge?.close();
});

async function choose(row: number) {
  const point = chart?.points.find((candidate) => candidate.row === row);
  if (loading || !bridge || !scope || !canCall || !point || point.value === 0) return;
  const date = point.label;
  const day = Date.parse(date);
  loading = true;
  selected = date;
  detailHeading = `Chats on ${dayLabel(date)} (UTC)`;
  detailStatus = "Loading chats…";
  details = [];
  try {
    const result = await bridge.details({
      ...scope,
      start: Math.max(scope.start, day),
      end: Math.min(scope.end, day + dayMs),
    });
    if (selected === date) showDetails(result);
  } catch (error) {
    if (selected === date) detailStatus = message(error);
  } finally {
    loading = false;
  }
}
</script>

<main class="bg-page px-5 py-4 text-body">
  <h1 class="text-xl font-semibold text-strong">Chats started by day</h1>
  {#if status}<p class="mt-2 text-muted" role="status">{status}</p>{/if}
  {#if chart}
    {#if chart.points.length}
      <ChartView
        kind="bar"
        points={chart.points}
        categories={chart.categories}
        title="Chats started by day"
        categoryTitle={chart.categoryTitle}
        valueTitle={chart.valueTitle}
        categoryLabel={dayLabel}
        showLegend={false}
        integer
        {...canPick ? { onselect: (row: number) => { void choose(row); } } : {}}
      />
    {:else}
      <p class="mt-2 text-muted">No chats in this range.</p>
    {/if}
    {#if chart.warnings.length}
      <p class="mt-2 text-muted" role="status">{chart.warnings.join(" ")}</p>
    {/if}
  {/if}
  {#if detailHeading}
    <section class="mt-4 border-t border-divider pt-3" aria-live="polite">
      <h2 class="font-semibold text-strong">{detailHeading}</h2>
      {#if detailStatus}<p class="mt-1 text-muted">{detailStatus}</p>{/if}
      <ul id="detail-rows" class="mt-2 space-y-2 break-words">
        {#each details as chat (`${chat.node}:${chat.id}`)}
          <li>{chat.title}<small class="block text-muted">{chat.agent} · {chat.node} · {chat.id}</small></li>
        {/each}
      </ul>
    </section>
  {/if}
</main>
