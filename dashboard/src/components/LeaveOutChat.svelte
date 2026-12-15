<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import {
  type Background,
  backgroundKey,
  backgroundStatus,
  changeBackground,
} from "../lib/background";

// Under a chat's notes, where background annotation is on: leave this chat
// out of it (nothing of it is sent, by background work or by a run), or
// take that back. Only where the dashboard takes the person's decisions.
let {
  id,
  node,
  status: given,
}: {
  id: string;
  node: string;
  /** A status to show instead of reading the service's, as stories do. */
  status?: Background;
} = $props();
const client = useQueryClient();
const query = createQuery(() => ({
  queryKey: backgroundKey,
  queryFn: ({ signal }: { signal: AbortSignal }) => backgroundStatus(signal),
  enabled: !given,
}));
const status = $derived(given ?? query.data);
const out = $derived(
  status?.exclusions.some((e) => e.kind === "chat" && e.node_id === node && e.value === id) ??
    false,
);
let acting = $state(false);
let failure = $state("");
async function flip(): Promise<void> {
  if (acting) return;
  acting = true;
  failure = "";
  const exclusion = { kind: "chat" as const, node_id: node, value: id };
  try {
    client.setQueryData(
      backgroundKey,
      await changeBackground(
        out ? { action: "include", exclusion } : { action: "exclude", exclusion },
      ),
    );
  } catch (error) {
    failure = error instanceof Error ? error.message : String(error);
  } finally {
    acting = false;
  }
}
</script>

{#if status && status.state !== "off"}
  <p class="meta lo">
    {#if out}Left out of background annotation. {/if}<button class="a" type="button" disabled={acting} onclick={() => void flip()}>{out ? "Take back" : "Leave out of background annotation"}</button>
  </p>
  {#if failure}<p class="meta lo-f" role="alert">{failure}</p>{/if}
{/if}

<style>
  .lo {
    margin: 6px 0 0;
  }
  .lo-f {
    color: var(--status-bad-text);
  }
</style>
