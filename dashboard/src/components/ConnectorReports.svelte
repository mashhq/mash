<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import { Switch } from "$lib/components/ui/switch";
import type { Sent, Wire } from "../lib/routes";
import { post } from "../lib/services.svelte";
import { statusOptions } from "../lib/status";

let { editable }: { editable: boolean } = $props();
const status = createQuery(() => statusOptions);
const client = useQueryClient();
const connectors = $derived(status.data?.connectors ?? []);
let changing = $state("");
let failure = $state<{ id: string; reason: string } | null>(null);

async function change(
  connector: Wire["ConnectorStatus"],
  action: Sent<"/api/services/connectors">["action"],
): Promise<void> {
  if (changing || !connector.control) return;
  changing = connector.id;
  failure = null;
  try {
    const control = await post("/api/services/connectors", {
      id: connector.id,
      action,
      generation: connector.control.generation,
    });
    client.setQueryData(
      statusOptions.queryKey,
      (previous) =>
        previous && {
          ...previous,
          connectors: previous.connectors.map((row) =>
            row.id === connector.id ? { ...row, control } : row,
          ),
        },
    );
    await client.invalidateQueries({ queryKey: statusOptions.queryKey });
  } catch (error) {
    failure = {
      id: connector.id,
      reason: error instanceof Error ? error.message : "The connector setting could not be saved.",
    };
  } finally {
    changing = "";
  }
}

function date(seconds: number): string {
  return new Date(seconds * 1000).toLocaleString();
}
</script>

{#if connectors.length}
  <section class="sec" aria-label="History connectors on this machine">
    <h2 class="h2">History connectors on this machine</h2>
    <div class="grid gap-2 sm:grid-cols-2">
      {#each connectors as connector (connector.id)}
        {@const report = connector.report}
        <article class="card min-w-0 p-4">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <h3 class="font-semibold">{connector.id}</h3>
            {#if editable && connector.roots.length && connector.control}
              <div class="flex items-center gap-2">
                <Switch
                  aria-label={`Enable ${connector.id}`}
                  bind:checked={() => connector.control?.enabled === true, (on) => { void change(connector, on ? "enable" : "disable"); }}
                  disabled={Boolean(changing)}
                />
                <button class="btn" type="button" disabled={Boolean(changing) || !connector.control.enabled || !status.data?.watching} onclick={() => change(connector, "restart")} aria-label={`Restart ${connector.id}`}>Restart</button>
              </div>
            {/if}
          </div>
          {#if failure?.id === connector.id}
            <p class="meta warn" role="alert">{failure.reason}</p>
          {/if}
          {#if connector.package_release}
            <p class="meta" title={connector.package_release.publisher_fingerprint}>
              Signed revision {connector.package_release.revision} · Publisher <code>{connector.package_release.publisher_fingerprint.slice(0, 12)}</code>
            </p>
          {/if}
          {#if connector.package_error}
            <p class="meta warn">{connector.package_error}</p>
          {:else if connector.roots.length === 0}
            <p class="meta">No source folders configured</p>
          {:else if connector.control?.enabled === false}
            <p class="meta">Disabled</p>
          {:else if connector.report_error}
            <p class="meta warn">Could not read the last scan report</p>
          {:else if report}
            <p class="meta">Last scan {date(report.checked_at)} · {report.scan.state}</p>
            {#if report.scan.state === "failed"}<p class="meta warn">{report.scan.reason}</p>{/if}
            {#if report.last_read_at != null}<p class="meta">Last successful source read {date(report.last_read_at)}</p>{/if}
          {:else}
            <p class="meta">Waiting for the first scan</p>
          {/if}
          {#if connector.roots.length}
            <ul class="mt-2 space-y-1">
              {#each connector.roots as root (root)}<li class="meta break-all"><code>{root}</code></li>{/each}
            </ul>
          {/if}
        </article>
      {/each}
    </div>
  </section>
{/if}
