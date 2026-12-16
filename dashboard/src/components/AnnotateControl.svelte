<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import NotepadIcon from "phosphor-svelte/lib/NotepadIcon";
import Icon from "$lib/components/Icon.svelte";
import { cancel, estimate, runStatus, start, type Target } from "../lib/annotations";
import AnnotateDialog, { type Estimating } from "./AnnotateDialog.svelte";
import AnnotateRun from "./AnnotateRun.svelte";

// Annotate, where the service offers it: the button opens the estimate, and
// only its confirmation starts a run. While a run of the group goes on its
// progress shows here with a way to cancel it (`compact` keeps to the button,
// as beside a chat); when it ends, the notes shown anywhere are read again.
// Nothing shows when the service's configuration does not annotate for
// this group.
let {
  target,
  compact = false,
}: {
  target: Target;
  /** Only the button, as in a chat's side panel. */
  compact?: boolean;
} = $props();
const client = useQueryClient();
const status = createQuery(() => ({
  queryKey: ["annotations", "run"],
  queryFn: ({ signal }: { signal: AbortSignal }) => runStatus(signal),
  refetchInterval: (query) => (query.state.data?.run?.state === "running" ? 2_000 : false),
}));
const run = $derived(status.data?.run ?? undefined);
let open = $state(false);
let retry = $state(false);
let estimating = $state<Estimating>({ state: "loading" });
let starting = $state(false);
let failure = $state("");
let started = $state<string | undefined>();
let cancelling = $state(false);

async function estimateNow(): Promise<void> {
  estimating = { state: "loading" };
  try {
    estimating = { state: "ready", estimate: await estimate(target, retry) };
  } catch (error) {
    estimating = {
      state: "failed",
      message: error instanceof Error ? error.message : String(error),
    };
  }
}
function begin(): void {
  retry = false;
  failure = "";
  open = true;
  void estimateNow();
}
let asked = false;
$effect(() => {
  if (open && retry !== asked) {
    asked = retry;
    void estimateNow();
  }
});
async function confirm(): Promise<void> {
  if (estimating.state !== "ready" || starting) return;
  starting = true;
  failure = "";
  try {
    const begun = await start(target, retry, estimating.estimate.token);
    started = begun.id;
    client.setQueryData(["annotations", "run"], { enabled: true, run: begun });
    open = false;
  } catch (error) {
    failure = error instanceof Error ? error.message : String(error);
  } finally {
    starting = false;
  }
}
async function stop(): Promise<void> {
  if (!run || cancelling) return;
  cancelling = true;
  try {
    await cancel(run.id);
    await status.refetch();
  } finally {
    cancelling = false;
  }
}
// When a run ends, every chat's notes are read again.
let last: string | undefined;
$effect(() => {
  const state = run ? `${run.id}:${run.state}` : undefined;
  if (last?.endsWith(":running") && state !== last) {
    void client.invalidateQueries({ queryKey: ["annotation"] });
  }
  last = state;
});
const running = $derived(run?.state === "running");
</script>

{#if status.data?.enabled}
  <span class="ac" class:compact>
    <button class="btn" class:sm={compact} type="button" disabled={running} title={running ? "A run is annotating chats" : undefined} onclick={begin}><Icon icon={NotepadIcon} size={13} />{running && compact ? "Annotating…" : "Annotate"}</button>
    {#if !compact && run && (running || run.id === started)}
      <AnnotateRun {run} {cancelling} oncancel={stop} oncontinue={begin} />
    {/if}
  </span>
  <AnnotateDialog bind:open bind:retry {estimating} {starting} {failure} onstart={() => void confirm()} />
{/if}

<style>
  .ac {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    min-width: 0;
  }
  .ac.compact {
    display: inline-flex;
    flex: none;
  }
</style>
