<script lang="ts">
import { onDestroy } from "svelte";
import { type Connection, checkConnection, requestConnection } from "../lib/server";

let {
  joined,
  address: initialAddress = "",
  machine: initialMachine = "",
}: {
  joined: () => void;
  address?: string;
  machine?: string;
} = $props();

let address = $state("");
let machine = $state("");
let starting = $state(false);
let checking = $state(false);
let connection = $state<Connection | null>(null);
let failure = $state("");
let request: AbortController | undefined;
let next: ReturnType<typeof setTimeout> | undefined;

function stop(): void {
  clearTimeout(next);
  request?.abort();
}

onDestroy(stop);

async function start(): Promise<void> {
  const controller = new AbortController();
  request = controller;
  starting = true;
  failure = "";
  try {
    connection = await requestConnection(
      address.trim() || initialAddress,
      machine.trim() || initialMachine,
      controller.signal,
    );
    if (!controller.signal.aborted) next = setTimeout(() => void check(), 2000);
  } catch (error) {
    if (!controller.signal.aborted) {
      failure = error instanceof Error ? error.message : "The request failed.";
    }
  } finally {
    starting = false;
  }
}

async function check(): Promise<void> {
  if (!connection || checking) return;
  const controller = new AbortController();
  request = controller;
  checking = true;
  failure = "";
  try {
    const status = await checkConnection(connection.request_id, controller.signal);
    if (controller.signal.aborted) return;
    switch (status) {
      case "pending":
        next = setTimeout(() => void check(), 3000);
        break;
      case "connected":
        connection = null;
        joined();
        break;
      case "expired":
        connection = null;
        failure = "This request expired. Ask the server to connect again.";
        break;
    }
  } catch (error) {
    if (!controller.signal.aborted) {
      failure = error instanceof Error ? error.message : "Ragabond could not check the request.";
    }
  } finally {
    checking = false;
  }
}
</script>

<section class="card flex flex-col gap-3" aria-label="Connect to a Ragabond server">
  {#if connection}
    <p role="status"><strong>Waiting for approval</strong></p>
    <p class="meta">In the server’s dashboard, open <strong>Machines → Connection requests</strong> and approve <strong>{connection.pending.node_id}</strong> with this matching code.</p>
    <p><code class="i text-lg tracking-wide">{connection.pending.code}</code></p>
    <p class="meta">Keep this page open. Ragabond connects automatically after approval.</p>
    {#if failure}
      <button class="btn self-start" type="button" disabled={checking} onclick={check}>Check again</button>
    {/if}
  {:else}
    <form class="flex flex-col gap-3" onsubmit={(event) => { event.preventDefault(); void start(); }}>
      <label class="flex flex-col gap-1">
        <span>Ragabond server address</span>
        <input class="field" placeholder={initialAddress || "https://ragabond.example.net"} required={!initialAddress} autocomplete="off" spellcheck="false" bind:value={address} />
      </label>
      <label class="flex flex-col gap-1">
        <span>This machine’s name</span>
        <input class="field" placeholder={initialMachine || "laptop"} required={!initialMachine} autocomplete="off" spellcheck="false" bind:value={machine} />
      </label>
      <button class="btn p self-start" type="submit" disabled={starting}>{starting ? "Requesting…" : "Request connection"}</button>
    </form>
  {/if}
  {#if failure}<p class="warn" role="alert">{failure}</p>{/if}
</section>
