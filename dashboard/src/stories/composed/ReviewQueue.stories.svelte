<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import ReviewQueue from "../../components/ReviewQueue.svelte";
import { everyReason, longQueue, nothingWaiting } from "../queueFixtures";

// The "Needs you" page: what waits for the reader, grouped by why. An empty
// queue is one calm line.
const { Story } = defineMeta({
  title: "Composed/ReviewQueue",
  component: ReviewQueue,
  parameters: {
    layout: "fullscreen",
    data: { route: "#/records/review", answers: { "/api/records/queue": everyReason } },
  },
  tags: ["screen"],
});
const route = "#/records/review";
const phone = { viewport: { value: "phone" } };
</script>

{#snippet page()}
  <div id="col"><main id="main" class="narrow" tabindex="-1"><ReviewQueue /></main></div>
{/snippet}

<Story name="Every reason" asChild>{@render page()}</Story>

<Story name="Nothing waiting" parameters={{ data: { route, answers: { "/api/records/queue": nothingWaiting } } }} asChild>
  {@render page()}
</Story>

<Story name="More than one page" parameters={{ data: { route, answers: { "/api/records/queue": longQueue } } }} asChild>
  {@render page()}
</Story>

<Story name="On a phone" tags={["phone"]} globals={phone} asChild>{@render page()}</Story>

<Story name="Nothing waiting on a phone" tags={["phone"]} globals={phone} parameters={{ data: { route, answers: { "/api/records/queue": nothingWaiting } } }} asChild>
  {@render page()}
</Story>
