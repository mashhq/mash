<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { waitFor } from "storybook/test";
import ReviewQueue from "../../components/ReviewQueue.svelte";
import { everyReason, longQueue, nothingWaiting, readOnly } from "../queueFixtures";

// The "Needs you" page: what waits for the reader, grouped by why. A review
// takes its item out and says so once at the top; an empty queue is one calm
// line. A dashboard that takes no review offers the agent's prompt alone.
const { Story } = defineMeta({
  title: "Composed/ReviewQueue",
  component: ReviewQueue,
  parameters: {
    layout: "fullscreen",
    data: { route: "#/records/review" },
  },
  tags: ["screen"],
});
const route = "#/records/review";
// Without an answer of its own a story reads the demo's queue, which takes
// reviews for as long as the story is open.
const every = { data: { route, answers: { "/api/records/queue": everyReason } } };
const phone = { viewport: { value: "phone" } };
</script>

{#snippet page()}
  <div id="col"><main id="main" class="narrow" tabindex="-1"><ReviewQueue /></main></div>
{/snippet}

<Story name="Every reason" parameters={every} asChild>{@render page()}</Story>

<Story name="Nothing waiting" parameters={{ data: { route, answers: { "/api/records/queue": nothingWaiting } } }} asChild>
  {@render page()}
</Story>

<Story name="More than one page" parameters={{ data: { route, answers: { "/api/records/queue": longQueue } } }} asChild>
  {@render page()}
</Story>

<Story name="Where reviews are not taken" parameters={{ data: { route, answers: { "/api/records/queue": readOnly } } }} asChild>
  {@render page()}
</Story>

<Story
  name="After keeping one"
  parameters={{ data: { route } }}
  play={async ({ canvas, userEvent }) => {
    const [keep] = await canvas.findAllByRole("button", { name: "Keep" });
    if (keep) await userEvent.click(keep);
    await canvas.findByText("Kept. Agents on every machine will see it.");
  }}
  asChild
>
  {@render page()}
</Story>

<Story
  name="After the last one"
  parameters={{ data: { route } }}
  play={async ({ canvas, userEvent }) => {
    // The demo's queue holds two; each Keep takes one out.
    for (const left of [1, 0]) {
      const [keep] = await canvas.findAllByRole("button", { name: "Keep" });
      if (keep) await userEvent.click(keep);
      await waitFor(() => {
        if (canvas.queryAllByRole("button", { name: "Keep" }).length !== left)
          throw new Error("the review has not been drawn yet");
      });
    }
    await canvas.findByText("Memory needs nothing from you.");
  }}
  asChild
>
  {@render page()}
</Story>

<Story name="On a phone" tags={["phone"]} globals={phone} parameters={every} asChild>{@render page()}</Story>

<Story name="Nothing waiting on a phone" tags={["phone"]} globals={phone} parameters={{ data: { route, answers: { "/api/records/queue": nothingWaiting } } }} asChild>
  {@render page()}
</Story>
