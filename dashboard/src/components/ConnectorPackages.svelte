<script lang="ts">
import { createQuery, queryOptions, useQueryClient } from "@tanstack/svelte-query";
import { stableRead } from "../lib/queries";
import type { Wire } from "../lib/routes";
import { get, post } from "../lib/services.svelte";
import { statusOptions } from "../lib/status";

const offersOptions = queryOptions({
  ...stableRead,
  queryKey: ["services", "connector-packages"],
  queryFn: ({ signal }) => get("/api/services/connector-packages", signal),
});
const offers = createQuery(() => offersOptions);
const client = useQueryClient();
let active = $state("");
let refusal = $state("");
let saved = $state("");

async function apply(offer: Wire["ConnectorOffer"]): Promise<void> {
  if (active) return;
  active = offer.id;
  refusal = "";
  saved = "";
  try {
    const installed = await post("/api/services/connector-packages", {
      id: offer.id,
      review: offer.review,
    });
    saved = `Installed ${installed.id} revision ${installed.revision}.`;
  } catch (error) {
    refusal = error instanceof Error ? error.message : "The package could not be installed.";
  } finally {
    await Promise.all([
      client.invalidateQueries({ queryKey: offersOptions.queryKey }),
      client.invalidateQueries({ queryKey: statusOptions.queryKey }),
    ]);
    active = "";
  }
}
</script>

{#if offers.data?.editable || offers.data?.packages.length || offers.data?.rejected.length || refusal || saved || offers.isError}
  <section class="sec" aria-label="Staged connector packages">
    <h2 class="h2">Staged connector packages</h2>
    {#if saved}<p class="meta" role="status">{saved}</p>{/if}
    {#if refusal}<p class="meta warn" role="alert">{refusal}</p>{/if}
    {#if offers.isError}<p class="meta warn" role="alert">Could not load staged packages: {offers.error.message}</p>{/if}
    {#if offers.data?.editable && !offers.data.packages.length && !offers.data.rejected.length && !saved}
      <p class="meta">Place a signed package in <code>connector-inbox</code> next to this machine’s <code>config.toml</code>, then select Check again.</p>
    {/if}
    <div class="grid gap-2 sm:grid-cols-2">
      {#each offers.data?.packages ?? [] as offer (offer.id)}
        <article class="card min-w-0 p-4">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <h3 class="font-semibold">{offer.id}</h3>
            {#if offers.data?.editable}
              <button class="btn" type="button" disabled={Boolean(active)} onclick={() => apply(offer)} aria-label={`${offer.installed_revision == null ? "Install" : "Update"} ${offer.id}`}>
                {offer.installed_revision == null ? "Install" : "Update"}
              </button>
            {/if}
          </div>
          <p class="meta">Signed revision {offer.revision}{offer.installed_revision == null ? "" : ` · Installed revision ${offer.installed_revision}`}</p>
          <p class="meta break-all">Publisher <code>{offer.publisher_fingerprint}</code></p>
          {#if offer.roots.length}
            <ul class="mt-2 space-y-1">
              {#each offer.roots as root (root)}<li class="meta break-all"><code>{root}</code></li>{/each}
            </ul>
          {:else}
            <p class="meta">No source folders configured</p>
          {/if}
        </article>
      {/each}
      {#each offers.data?.rejected ?? [] as package_ (package_.id)}
        <article class="card min-w-0 p-4">
          <h3 class="font-semibold">{package_.id}</h3>
          <p class="meta warn">{package_.reason}</p>
        </article>
      {/each}
    </div>
  </section>
{/if}
