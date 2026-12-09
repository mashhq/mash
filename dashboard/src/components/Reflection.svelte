<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import { onDestroy } from "svelte";
import { MashError } from "../lib/api";
import { assistantOptions } from "../lib/assistant";
import { generateReflection, reflectionOptions } from "../lib/reflection";
import { factsOptions } from "../lib/reflectionFacts";
import { defaultPeriod, type Period, periodChoices, readerTimeZone } from "../lib/reflectionPeriod";
import QueryError from "./QueryError.svelte";
import ReflectionView from "./ReflectionView.svelte";
import Skeleton from "./Skeleton.svelte";

// "Your month", the front page of Insights: reads the period's reflection,
// and asks Mashy to write it when the reader says so. The facts are read
// fresh each time; the written part is the one Mash kept, while it matches.
const client = useQueryClient();
const choices = periodChoices(Date.now(), readerTimeZone());
let period = $state<Period>(defaultPeriod(choices));
const reflection = createQuery(() => reflectionOptions(period));
const assistant = createQuery(() => assistantOptions);
// The server names the Insights runtime as what is missing with its typed
// error; then the facts that need only SQL are counted instead.
const runtimeMissing = $derived(
  reflection.error instanceof MashError && reflection.error.recommendedAction === "insights install"
    ? reflection.error.detail
    : "",
);
const facts = createQuery(() => factsOptions(period, runtimeMissing !== ""));
let generating = $state(false);
let failure = $state("");
let controller: AbortController | null = null;
onDestroy(() => controller?.abort());

function choose(next: Period): void {
  controller?.abort();
  generating = false;
  failure = "";
  period = next;
}
async function generate(): Promise<void> {
  const asked = period;
  controller?.abort();
  controller = new AbortController();
  generating = true;
  failure = "";
  try {
    await generateReflection(asked, controller.signal);
    await client.invalidateQueries({ queryKey: reflectionOptions(asked).queryKey });
  } catch (error) {
    if (!controller.signal.aborted)
      failure = error instanceof Error ? error.message : "Mashy could not write the reflection.";
  } finally {
    if (asked === period) generating = false;
  }
}
function refresh(): void {
  failure = "";
  void (runtimeMissing ? facts.refetch() : reflection.refetch());
}
</script>

{#if reflection.isPending}
  <Skeleton rows={5} />
{:else if reflection.data || runtimeMissing}
  <ReflectionView
    {period}
    {choices}
    reflection={reflection.data ?? null}
    facts={facts.data ?? null}
    {runtimeMissing}
    mashy={assistant.data?.enabled === true}
    {generating}
    {failure}
    refreshing={reflection.isFetching || facts.isFetching}
    onperiod={choose}
    ongenerate={() => void generate()}
    onrefresh={refresh}
  />
  {#if runtimeMissing}<QueryError title="Could not count this month" query={facts} />{/if}
{:else}
  <QueryError title="Could not read your month" query={reflection} />
{/if}
