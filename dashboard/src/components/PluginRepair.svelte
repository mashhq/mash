<script lang="ts">
import { useQueryClient } from "@tanstack/svelte-query";
import ArrowClockwiseIcon from "phosphor-svelte/lib/ArrowClockwiseIcon";
import ArrowsClockwiseIcon from "phosphor-svelte/lib/ArrowsClockwiseIcon";
import CheckIcon from "phosphor-svelte/lib/CheckIcon";
import WarningIcon from "phosphor-svelte/lib/WarningIcon";
import WrenchIcon from "phosphor-svelte/lib/WrenchIcon";
import { onDestroy } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import { type RepairResult, type RepairStage, repairPlugin } from "../lib/pluginRepair";
import { reinstallPlugin, serviceHistory, serviceRequestId } from "../lib/services.svelte";
import ToneIcon from "./ToneIcon.svelte";

// Reinstall on this dashboard’s computer; restarting the agent remains the person’s step.
let {
  machineId,
  build,
  agentName,
  result,
  onresult,
}: {
  machineId: string;
  build: string;
  agentName: string;
  result: RepairResult | undefined;
  onresult: (result: RepairResult | undefined) => void;
} = $props();
const client = useQueryClient();
let stage = $state<RepairStage | null>(null);
const controller = new AbortController();
onDestroy(() => controller.abort());

function sleep(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(resolve, ms);
    signal.addEventListener("abort", () => {
      clearTimeout(timer);
      reject(new Error("Stopped watching; check the agent setup again."));
    });
  });
}
async function run(): Promise<void> {
  onresult(undefined);
  const outcome = await repairPlugin(
    { machine: machineId, build },
    {
      reinstall: reinstallPlugin,
      serviceHistory,
      requestId: serviceRequestId,
      sleep,
    },
    (next) => {
      stage = next;
    },
    controller.signal,
  );
  stage = null;
  onresult(outcome);
}
function start(): void {
  void run();
}
// After a fix, the setup is read again to see whether the plugin is current.
let checking = $state(false);
async function checkAgain(): Promise<void> {
  checking = true;
  try {
    await client.invalidateQueries({ queryKey: ["service-setup", machineId] });
  } finally {
    checking = false;
  }
}

type Mark = "todo" | "running" | "done" | "failed";
const reinstallMark = $derived<Mark>(
  stage?.stage === "reinstalling"
    ? "running"
    : result?.ok
      ? "done"
      : result?.failed === "reinstall"
        ? "failed"
        : "todo",
);
const word: Record<Mark, string> = {
  todo: "",
  running: "Running…",
  done: "Done",
  failed: "Did not finish",
};
const busy = $derived(stage !== null);
</script>

{#snippet mark(state: Mark)}
  {#if state !== "todo"}
    {@const tone = state === "done" ? "ok" : state === "failed" ? "warn" : "run"}
    <span class="rp-mark tone-{tone}" role={state === "running" ? "status" : undefined}><ToneIcon {tone} size={14} />{word[state]}</span>
  {/if}
{/snippet}

<div class="rp" role="group" aria-label="Fix the plugin on {machineId}">
  <!-- The steps are said once the fix starts; before that, one line says what the button does. -->
  {#if stage || result}
    <ol>
      <li><span>Reinstall the plugin there, as <code>mash init --yes --no-index</code> does. {@render mark(reinstallMark)}</span></li>
      <li>
        <span class:rp-left={result?.ok}>Restart {agentName} on {machineId}. {#if result?.ok}<strong>This one is yours:</strong> {agentName} loads its plugins when it starts, so Ragabond cannot do it for you.{:else}You do this one: Ragabond cannot restart it.{/if}</span>
      </li>
    </ol>
  {:else}
    <p class="meta rp-note">Update Ragabond first if needed, then reinstall the plugin on this computer. Restarting the agent afterwards is up to you.</p>
  {/if}
  {#if result?.ok}
    <p class="ok rp-out" role="status"><Icon icon={CheckIcon} size={16} /><span><strong>Plugin reinstalled on {machineId}.</strong> {result.message}</span></p>
    <div class="rp-acts"><button class="btn sm" type="button" disabled={checking} onclick={checkAgain}><Icon icon={ArrowsClockwiseIcon} size={14} />{checking ? "Checking…" : "Check the plugin again"}</button></div>
  {:else if result}
    <p class="warn rp-out" role="alert"><Icon icon={WarningIcon} size={16} state="strong" /><span>{result.message} You can also do it by hand: see the steps below.</span></p>
    <div class="rp-acts"><button class="btn sm" type="button" onclick={start}><Icon icon={ArrowClockwiseIcon} size={14} />Try again</button></div>
  {:else}
    <div class="rp-acts">
      <button class="btn p" type="button" disabled={busy} onclick={start}><Icon icon={WrenchIcon} size={15} state="strong" />Reinstall the plugin</button>
    </div>
  {/if}
</div>

<style>
  /* The automated steps reuse the warning's numbered list; these place the
     button, the result and each step's state beside it. */
  .rp {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .rp ol {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding-left: 18px;
    font-size: 13.5px;
    color: var(--text-body);
  }
  .rp li {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .rp code {
    padding: 1px 6px;
    border-radius: var(--radius-2);
    background: var(--surface-muted);
    font: 12.5px var(--type-mono);
    color: var(--text-strong);
  }
  .rp-mark {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin-left: 4px;
    font-size: 13px;
    font-weight: var(--weight-strong);
    vertical-align: middle;
  }
  .rp-detail {
    overflow-wrap: anywhere;
  }
  .rp-left {
    color: var(--text-strong);
  }
  .rp-note,
  .rp-out {
    margin: 0;
  }
  .rp-out {
    display: flex;
    gap: 8px;
    overflow-wrap: anywhere;
  }
  .rp-out :global(svg) {
    flex: none;
    margin-top: 3px;
  }
  .rp-out span {
    color: var(--text-body);
  }
  .rp-acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .rp-acts .btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
</style>
