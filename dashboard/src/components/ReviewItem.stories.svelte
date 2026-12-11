<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { screen } from "storybook/test";
import { ReviewRefused } from "../lib/review";
import { reasons } from "../lib/reviewQueue";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { openedByPointer } from "../stories/play";
import { itemOf, queue } from "../stories/queueFixtures";
import ReviewItem from "./ReviewItem.svelte";

// One thing in the "Needs you" queue. Where the dashboard takes reviews its
// buttons record the reader's decision, and withdrawing a memory asks first;
// the prompt for the reader's agent stays beside them. Where it takes none,
// the prompt is the one action.
const saved = async (): Promise<void> => {};
const saving = (): Promise<void> => new Promise(() => {});
const refused = (): Promise<void> => Promise.reject(new ReviewRefused("", false));
const changed = (): Promise<void> => Promise.reject(new ReviewRefused("", true));
const { Story } = defineMeta({
  title: "Blocks/ReviewItem",
  component: ReviewItem,
  args: { item: itemOf("unconfirmed"), localNode: "laptop", decide: saved },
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
  name="Saving"
  args={{ decide: saving }}
  play={async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Keep" }));
    await canvas.findByText("Saving…");
  }}
/>

<Story
  name="Not changed"
  args={{ decide: refused }}
  play={async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Keep" }));
    await canvas.findByText("Not changed. Try again.");
  }}
/>

<Story
  name="The list had changed"
  args={{ decide: changed }}
  play={async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Keep" }));
    await canvas.findByText(/this list had changed/);
  }}
/>

<Story
  name="Asks before withdrawing"
  play={async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Withdraw" }));
    await screen.findByRole("dialog");
    await openedByPointer();
  }}
/>

<Story
  name="Asks before this one holds"
  args={{ item: itemOf("conflict") }}
  play={async ({ canvas, userEvent }) => {
    const [first] = canvas.getAllByRole("button", { name: "This one holds" });
    if (first) await userEvent.click(first);
    await screen.findByRole("dialog");
    await openedByPointer();
  }}
/>

<Story
  name="Copied"
  play={async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Review with my agent" }));
    await canvas.findByText(/Copied|Copy this into your agent/);
  }}
/>

<Story
  name="Forget copied"
  play={async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Forget" }));
    await canvas.findByText(/asks before removing|Copy this into your agent/);
  }}
/>

<Story name="Every reason" asChild>
  <Cases width={860}>
    {#each reasons as reason (reason)}
      <Case label={reason}><ReviewItem item={itemOf(reason)} localNode="laptop" decide={saved} /></Case>
    {/each}
    {#if elsewhere}<Case label="saved on another machine"><ReviewItem item={elsewhere} localNode="laptop" decide={saved} /></Case>{/if}
  </Cases>
</Story>

<Story name="Where reviews are not taken" asChild>
  <Cases width={860}>
    {#each reasons as reason (reason)}
      <Case label={reason}><ReviewItem item={itemOf(reason)} localNode="laptop" /></Case>
    {/each}
    {#if elsewhere}<Case label="saved on another machine"><ReviewItem item={elsewhere} localNode="laptop" /></Case>{/if}
  </Cases>
</Story>

<Story name="On a phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} asChild>
  <Cases>
    <Case label="conflict"><ReviewItem item={itemOf("conflict")} localNode="laptop" decide={saved} /></Case>
    <Case label="unconfirmed"><ReviewItem item={itemOf("unconfirmed")} localNode="laptop" decide={saved} /></Case>
    <Case label="source changed"><ReviewItem item={itemOf("source_changed")} localNode="laptop" decide={saved} /></Case>
  </Cases>
</Story>
