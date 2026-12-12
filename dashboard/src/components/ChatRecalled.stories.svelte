<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import type { NativeRecord } from "../lib/records";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { recalledRecords } from "../stories/fixtures";
import ChatRecalled from "./ChatRecalled.svelte";

// Beside a chat: the memories its agent was given at the start or asked for,
// from the demo's made-up usage log. With none, nothing is shown at all.
const all = recalledRecords();
const how = (asked: number, injected: number): NativeRecord[] =>
  all.flatMap((record) =>
    record.reads && record.reads.asked === asked && record.reads.injected === injected
      ? [record]
      : [],
  );
const given = how(0, 1);
const asked = how(2, 0);
const both = how(1, 1);
const back = "#/chat/sign-in-tokens?node=laptop";
const since = all[0]?.reads?.since ?? 0;
const { Story } = defineMeta({
  title: "Blocks/ChatRecalled",
  component: ChatRecalled,
  args: { records: all, started: since + 86_400_000, back },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases>
    <Case label="none" note="nothing recalled, or no usage log: the section is not shown">
      <div class="column"><ChatRecalled records={[]} started={undefined} {back} /></div>
    </Case>
    <Case label="given at the start" note="Mash's plugin gave it to the agent unasked">
      <div class="column"><ChatRecalled records={given} started={since + 86_400_000} {back} /></div>
    </Case>
    <Case label="asked for" note="the agent asked Mash for it during the chat">
      <div class="column"><ChatRecalled records={asked} started={since + 86_400_000} {back} /></div>
    </Case>
    <Case label="both" note="given at the start, then asked for again">
      <div class="column"><ChatRecalled records={both} started={since + 86_400_000} {back} /></div>
    </Case>
    <Case label="all three" note="as the demo's sign-in chat shows them">
      <div class="column"><ChatRecalled records={all} started={since + 86_400_000} {back} /></div>
    </Case>
    <Case label="the log began after the chat" note="it says since when it holds reads">
      <div class="column"><ChatRecalled records={all} started={since - 86_400_000} {back} /></div>
    </Case>
  </Cases>
</Story>

<style>
  .column {
    width: 260px;
  }
</style>
