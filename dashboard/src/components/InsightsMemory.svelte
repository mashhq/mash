<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import { onChange } from "../lib/live";
import { type MemoryQuestion, runMemory, usageLog } from "../lib/memoryQueries";
import { memoryData } from "../lib/memoryRows";
import { catalogOptions, stableRead } from "../lib/queries";
import { scope } from "../lib/scope.svelte";
import MemoryInsightView from "./MemoryInsightView.svelte";
import QueryError from "./QueryError.svelte";
import Skeleton from "./Skeleton.svelte";

// Reads the Insights Memory tab: the saved records, their reads, their
// confirmations and the empty recalls, through Insights' query route, and
// the usage log's state. The memory lists follow live changes, so this does
// too: a change to memory reads it again.
const { timeZone }: { timeZone: string } = $props();
const client = useQueryClient();
const catalog = createQuery(() => catalogOptions);
const machines = $derived(scope.resolve(catalog.data?.localNode));
const read = (question: MemoryQuestion) =>
  createQuery(() => ({
    ...stableRead,
    queryKey: ["insights", "memory", question, machines],
    enabled: machines !== null,
    queryFn: ({ signal }: { signal: AbortSignal }) =>
      machines ? runMemory(question, machines, signal) : Promise.reject(new Error("No machine.")),
  }));
const records = read("records");
const reads = read("reads");
const confirmations = read("confirmations");
const misses = read("misses");
const log = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "memory", "log", machines],
  enabled: machines !== null,
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    machines ? usageLog(machines, signal) : Promise.reject(new Error("No machine.")),
}));
// The saved records are the page; the usage log's reads add to it, so one of
// them failing leaves the rest drawn with the failure said above it.
const settled = $derived(
  [reads, confirmations, misses, log].every((query) => !query.isPending || !query.isFetching),
);
const data = $derived(
  records.data && settled
    ? memoryData({
        records: records.data,
        reads: reads.data ?? null,
        confirmations: confirmations.data ?? null,
        misses: misses.data ?? null,
      })
    : null,
);
$effect(() =>
  onChange((event) => {
    if (event.records || event.all)
      void client.invalidateQueries({ queryKey: ["insights", "memory"] });
  }),
);
</script>

<section aria-label="Memory">
  <QueryError title="Could not read saved memory" query={records} />
  <QueryError title="Could not read what agents asked for" query={reads} />
  <QueryError title="Could not read confirmations" query={confirmations} />
  <QueryError title="Could not read the recalls that found nothing" query={misses} />
  <QueryError title="Could not read the usage log's state" query={log} />
  {#if data}
    <MemoryInsightView {data} log={log.data ?? null} {timeZone} now={Date.now()} />
  {:else if !records.error}
    <Skeleton rows={5} />
  {/if}
</section>
