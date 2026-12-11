<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import RecordsView from "../../components/RecordsView.svelte";
import { everyReason, nothingWaiting } from "../queueFixtures";

// The Memory page. While something waits for the reader it says so in one
// line above the list; a memory that needs nothing says nothing.
const { Story } = defineMeta({
  title: "Composed/Memory",
  component: RecordsView,
  parameters: {
    layout: "fullscreen",
    data: { route: "#/records", answers: { "/api/records/queue": nothingWaiting } },
  },
  tags: ["screen"],
});
</script>

{#snippet page()}
  <div id="col"><main id="main" tabindex="-1"><RecordsView params="" /></main></div>
{/snippet}

<Story name="Healthy" asChild>{@render page()}</Story>

<Story name="Needs you" parameters={{ data: { route: "#/records", answers: { "/api/records/queue": everyReason } } }} asChild>
  {@render page()}
</Story>
