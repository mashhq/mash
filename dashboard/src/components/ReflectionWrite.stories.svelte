<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionPeriod } from "../stories/reflectionFixtures";
import ReflectionWrite from "./ReflectionWrite.svelte";

// How a month's written part stands: Mashy writing it by itself, failing
// with Try again, offered again for a changed month, or not set up.
const period = reflectionPeriod;
const onwrite = () => undefined;
const writing = {
  state: "writing",
  attempt: "story-month",
  started_at: "2026-12-09T12:00:00Z",
} as const;
const failed = {
  state: "failed",
  attempt: "story-month",
  reason:
    "Mashy's reflection did not pass Mash's checks after one correction, so nothing was saved:\nobservations[0].evidence[0]: quote is not in that message; copy its exact words.",
  at: "2026-12-09T12:03:00Z",
} as const;
const { Story } = defineMeta({
  title: "Blocks/ReflectionWrite",
  component: ReflectionWrite,
  args: { period, mashy: true, chats: 14, writing, onwrite },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={720}>
    <Case label="Mashy writing"><ReflectionWrite {period} mashy chats={14} {writing} {onwrite} /></Case>
    <Case label="failed, with Try again"><ReflectionWrite {period} mashy chats={14} writing={failed} {onwrite} /></Case>
    <Case label="history changed, Write again"><ReflectionWrite {period} mashy stale chats={14} {onwrite} /></Case>
    <Case label="Mashy not set up"><ReflectionWrite {period} mashy={false} chats={14} {onwrite} /></Case>
    <Case label="no chats this month"><ReflectionWrite {period} mashy chats={0} {onwrite} /></Case>
  </Cases>
</Story>

<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
