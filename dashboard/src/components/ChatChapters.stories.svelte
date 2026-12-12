<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { storyChapters, storyRunChapters } from "../stories/fixtures";
import ChatChapters from "./ChatChapters.svelte";

const { Story } = defineMeta({
  title: "Blocks/ChatChapters",
  component: ChatChapters,
  args: { chapters: storyChapters(), current: 1, timeZone: "Europe/Berlin", onchapter: () => {} },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases>
    <Case label="without names" note="the default: where each sits, the opening request quoted beneath">
      <div class="column"><ChatChapters chapters={storyChapters()} current={2} timeZone="Europe/Berlin" onchapter={() => {}} /></div>
    </Case>
    <Case label="with Mashy's names" note="after Summarize: the summary above, a name and a line for each">
      <div class="column"><ChatChapters chapters={storyChapters(true)} current={0} timeZone="Europe/Berlin" onchapter={() => {}} /></div>
    </Case>
    <Case label="one long agent run" note="divided by its messages, with no names">
      <div class="column"><ChatChapters chapters={storyRunChapters()} current={-1} timeZone="Europe/Berlin" onchapter={() => {}} /></div>
    </Case>
  </Cases>
</Story>

<Story name="Summarize" asChild>
  <Cases>
    <Case label="Mashy not set up" note="nothing is offered">
      <div class="column"><ChatChapters chapters={storyChapters()} current={-1} timeZone="Europe/Berlin" onchapter={() => {}} /></div>
    </Case>
    <Case label="idle" note="Mashy is set up and nothing is named yet">
      <div class="column"><ChatChapters chapters={storyChapters()} current={-1} timeZone="Europe/Berlin" summarizing={{ state: "idle" }} onsummarize={() => {}} onchapter={() => {}} /></div>
    </Case>
    <Case label="summarizing" note="one request is under way">
      <div class="column"><ChatChapters chapters={storyChapters()} current={-1} timeZone="Europe/Berlin" summarizing={{ state: "busy" }} onsummarize={() => {}} onchapter={() => {}} /></div>
    </Case>
    <Case label="done" note="named; nothing left to press">
      <div class="column"><ChatChapters chapters={storyChapters(true)} current={-1} timeZone="Europe/Berlin" summarizing={{ state: "idle" }} onsummarize={() => {}} onchapter={() => {}} /></div>
    </Case>
    <Case label="failed" note="nothing was kept; pressing again sends a new request">
      <div class="column"><ChatChapters chapters={storyChapters()} current={-1} timeZone="Europe/Berlin" summarizing={{ state: "failed", message: "Mashy's summary did not pass Mash's checks after one correction, so nothing was kept." }} onsummarize={() => {}} onchapter={() => {}} /></div>
    </Case>
  </Cases>
</Story>

<style>
  .column {
    width: 260px;
  }
</style>
