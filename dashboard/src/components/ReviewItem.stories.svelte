<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { reasons } from "../lib/reviewQueue";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { itemOf, queue } from "../stories/queueFixtures";
import ReviewItem from "./ReviewItem.svelte";

// One thing in the "Needs you" queue. Its one action copies a prompt for the
// reader's agent; a memory saved on another machine says to run it there.
const { Story } = defineMeta({
  title: "Blocks/ReviewItem",
  component: ReviewItem,
  args: { item: itemOf("unconfirmed"), localNode: "laptop" },
});
const elsewhere = queue.items.find(
  (item) => item.reason === "unconfirmed" && item.records[0]?.record.node === "desktop",
);
</script>

<Story name="Unconfirmed" />

<Story name="Conflict" args={{ item: itemOf("conflict") }} />

<Story name="May conflict" args={{ item: itemOf("may_conflict") }} />

<Story name="Source changed" args={{ item: itemOf("source_changed") }} />

<Story name="Not asked for in 90 days" args={{ item: itemOf("unasked_90_days") }} />

<Story
  name="Copied"
  play={async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Review with my agent" }));
    await canvas.findByText(/Copied|Copy this into your agent/);
  }}
/>

<Story name="Every reason" asChild>
  <Cases width={860}>
    {#each reasons as reason (reason)}
      <Case label={reason}><ReviewItem item={itemOf(reason)} localNode="laptop" /></Case>
    {/each}
    {#if elsewhere}<Case label="saved on another machine"><ReviewItem item={elsewhere} localNode="laptop" /></Case>{/if}
  </Cases>
</Story>

<Story name="On a phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} asChild>
  <Cases>
    <Case label="conflict"><ReviewItem item={itemOf("conflict")} localNode="laptop" /></Case>
    <Case label="source changed"><ReviewItem item={itemOf("source_changed")} localNode="laptop" /></Case>
  </Cases>
</Story>
