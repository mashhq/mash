<script lang="ts">
import SkeletonBar from "./SkeletonBar.svelte";

// Placeholder rows shown while a page's first read is in flight.
let { rows = 4 }: { rows?: number } = $props();
</script>

<div role="status" aria-label="Loading">
  {#each { length: rows } as _, index (index)}
    <!-- A title, a longer line and a short one, as a result row reads. -->
    <div class="skrow">
      <SkeletonBar height={10} width={`${50 + ((index * 17) % 25)}%`} />
      <SkeletonBar width={`${70 + ((index * 11) % 20)}%`} />
      <SkeletonBar width={`${28 + ((index * 13) % 18)}%`} />
    </div>
  {/each}
</div>
