<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import NeedsYou from "./NeedsYou.svelte";

// The Memory page's one line about the queue. It is drawn only while
// something waits.
const { Story } = defineMeta({
  title: "Blocks/NeedsYou",
  component: NeedsYou,
  args: { count: 4 },
});
</script>

<Story name="Several" />

<Story name="States" asChild>
  <Cases width={760}>
    <Case label="one"><NeedsYou count={1} /></Case>
    <Case label="several"><NeedsYou count={4} /></Case>
    <Case label="many"><NeedsYou count={1280} /></Case>
    <Case label="none" note="nothing is drawn"><NeedsYou count={0} /></Case>
  </Cases>
</Story>
