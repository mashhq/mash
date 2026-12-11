<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { setupOptions } from "../lib/agentSetup";
import { type Fix, healthAreas } from "../lib/health";
import { serviceAccessOptions, serviceOptions } from "../lib/services.svelte";
import { statusOptions } from "../lib/status";
import HealthStrip from "./HealthStrip.svelte";
import PluginFix from "./PluginFix.svelte";

// The overview's health strip, read from what the dashboard already checks:
// this machine's status, its services and every machine's, and its agents'
// setup. A part this dashboard cannot check says so quietly.
const status = createQuery(() => statusOptions);
const access = createQuery(() => serviceAccessOptions);
const enabled = $derived(access.data !== undefined);
const fleet = createQuery(() => serviceOptions(enabled));
const local = $derived(access.data?.localNode ?? "");
const setup = createQuery(() => setupOptions(local, enabled));
const areas = $derived(
  healthAreas({ local, status: status.data, machines: fleet.data, setup: setup.data }),
);
</script>

{#snippet plugin(fix: Extract<Fix, { kind: "plugin" }>)}
  <PluginFix machine={fix.machine} build={fix.build} agentName={fix.agents} byHand={fix.byHand} />
{/snippet}

{#if status.data || fleet.data}
  <HealthStrip {areas} {plugin} />
{/if}
