<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { statusOptions } from "../lib/status";
import AgentMark from "./AgentMark.svelte";
import ToneIcon from "./ToneIcon.svelte";

const status = createQuery(() => statusOptions);
</script>

{#if status.data?.exporterError}<p class="meta warn" role="alert">Exporter reports could not be read: {status.data.exporterError}</p>{/if}
{#if status.data?.exporters?.length}
  <section class="sec" aria-label="Custom exporters on this machine">
    <h2 class="h2">Custom exporters on this machine</h2>
    <p class="meta">The last completed inbox scan. Run <code>mash index</code> after exporting new history.</p>
    {#each status.data.exporters as report (report.exporter)}
      <article class="card p-4">
        <p class="flex items-center gap-2"><AgentMark agent={`custom:${report.exporter}`} size="sm" /><strong>{report.exporter}</strong><ToneIcon tone={report.rejected ? "warn" : "ok"} size={14} /><span class="meta">{report.files} files checked · {report.rejected} rejected</span></p>
        <p class="meta">Checked {new Date(report.checked_at * 1000).toLocaleString()}</p>
        {#if report.problems.length}<ul class="mt-2 space-y-1">{#each report.problems as problem}<li><code>{problem.file}</code>: {problem.reason}</li>{/each}</ul>{/if}
        {#if report.omitted_problems}<p class="meta">{report.omitted_problems} more problems omitted.</p>{/if}
      </article>
    {/each}
  </section>
{/if}
