<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { homeTimeZoneOptions } from "../lib/homeTimeZone";
import QueryError from "./QueryError.svelte";
import ReflectionMonth from "./ReflectionMonth.svelte";
import Skeleton from "./Skeleton.svelte";

// "Your month", the front page of Insights. Months, days and hours are
// counted in the home time zone the machine's configuration names, never
// the browser's, so every device reads, and Mashy writes, the same month.
const zone = createQuery(() => homeTimeZoneOptions);
</script>

{#if zone.isPending}
  <Skeleton rows={5} />
{:else if zone.data}
  {#key zone.data}<ReflectionMonth timeZone={zone.data} />{/key}
{:else}
  <QueryError title="Could not read Insights' time zone" query={zone} />
{/if}
