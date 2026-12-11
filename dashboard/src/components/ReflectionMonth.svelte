<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import { MashError, type Reflection } from "../lib/api";
import { assistantOptions } from "../lib/assistant";
import {
  reflectionOptions,
  writeReflection,
  writesItself,
  writingEnded,
  writingOptions,
} from "../lib/reflection";
import { factsOptions } from "../lib/reflectionFacts";
import { defaultPeriod, type Period, periodChoices } from "../lib/reflectionPeriod";
import QueryError from "./QueryError.svelte";
import ReflectionView from "./ReflectionView.svelte";
import Skeleton from "./Skeleton.svelte";

// "Your month" in the home time zone: reads the period's reflection, and
// when nothing is written yet and Mashy is set up, has Mashy write it
// without being asked. While Mashy writes, only how the writing stands is
// asked, which is cheap; the month is read again once the writing ends. The
// facts are read fresh each time; the written part is the one Mash kept,
// while it matches.
let { timeZone }: { timeZone: string } = $props();
const client = useQueryClient();
// The page is made again when the home zone changes, so the months are its.
// svelte-ignore state_referenced_locally
const choices = periodChoices(Date.now(), timeZone);
let period = $state<Period>(defaultPeriod(choices));
const reflection = createQuery(() => reflectionOptions(period));
const assistant = createQuery(() => assistantOptions);
const writing = createQuery(() => ({
  ...writingOptions(period, reflection.data?.writing ?? null),
  enabled: reflection.data?.writing?.state === "writing",
}));
$effect(() => {
  if (!reflection.data || reflection.isFetching) return;
  const read = { writing: reflection.data.writing, at: reflection.dataUpdatedAt };
  if (writingEnded(read, { writing: writing.data, at: writing.dataUpdatedAt }))
    void client.invalidateQueries({ queryKey: reflectionOptions(period).queryKey });
});
// The server names the Insights runtime as what is missing with its typed
// error; then the facts that need only SQL are counted instead.
const runtimeMissing = $derived(
  reflection.error instanceof MashError && reflection.error.recommendedAction === "insights install"
    ? reflection.error.detail
    : "",
);
const facts = createQuery(() => factsOptions(period, runtimeMissing !== ""));
const mashy = $derived(assistant.data?.enabled === true);
let refused = $state("");

/** Ask for the month to be written, and show at once that it is. */
async function write(asked: Period, automatic: boolean): Promise<void> {
  refused = "";
  const key = reflectionOptions(asked).queryKey;
  try {
    const writing = await writeReflection(asked, automatic);
    client.setQueryData(writingOptions(asked, writing).queryKey, writing);
    client.setQueryData<Reflection>(key, (old) => (old ? { ...old, writing } : old));
  } catch (error) {
    if (asked === period)
      refused = error instanceof Error ? error.message : "Mashy could not start.";
  }
}
$effect(() => {
  if (reflection.data && writesItself(period, reflection.data, mashy)) void write(period, true);
});
function refresh(): void {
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
    {mashy}
    {refused}
    refreshing={reflection.isFetching || facts.isFetching}
    onperiod={(next) => {
      refused = "";
      period = next;
    }}
    onwrite={() => void write(period, false)}
    onrefresh={refresh}
  />
  {#if runtimeMissing}<QueryError title="Could not count this month" query={facts} />{/if}
{:else}
  <QueryError title="Could not read your month" query={reflection} />
{/if}
