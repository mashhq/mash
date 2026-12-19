<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { statusOptions } from "../lib/status";

const status = createQuery(() => statusOptions);
const connectors = $derived(status.data?.connectors ?? []);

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
          <h3 class="font-semibold">{connector.id}</h3>
          {#if connector.package_error}
            <p class="meta warn">{connector.package_error}</p>
          {:else if connector.roots.length === 0}
            <p class="meta">No source folders configured</p>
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
