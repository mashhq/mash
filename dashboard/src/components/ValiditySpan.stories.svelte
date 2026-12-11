<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { now } from "../stories/fixtures";
import ValiditySpan from "./ValiditySpan.svelte";

// When a memory held, in the home time zone's days.
const DAY = 86_400_000;
const from = now - 40 * DAY;

const { Story } = defineMeta({
  title: "Blocks/ValiditySpan",
  component: ValiditySpan,
  args: { from, until: null, now },
});
</script>

<Story name="Still holds" />

<Story name="Ended" args={{ until: now - 9 * DAY }} />

<Story name="Forms" asChild>
  <Cases width={260}>
    <Case label="still holds"><ValiditySpan {from} until={null} {now} /></Case>
    <Case label="ended" note="replaced or withdrawn"><ValiditySpan {from} until={now - 9 * DAY} {now} /></Case>
    <Case label="across years"><ValiditySpan from={now - 500 * DAY} until={now - 9 * DAY} {now} /></Case>
    <Case label="since an earlier year"><ValiditySpan from={now - 500 * DAY} until={null} {now} /></Case>
    <Case label="not yet effective"><ValiditySpan from={now + 12 * DAY} until={null} {now} /></Case>
    <Case label="start unknown"><ValiditySpan from={null} until={now - 9 * DAY} {now} /></Case>
    <Case label="nothing known" note="nothing is drawn"><ValiditySpan from={null} until={null} {now} /></Case>
    <Case label="without the calendar"><ValiditySpan {from} until={null} {now} icon={false} /></Case>
  </Cases>
</Story>
