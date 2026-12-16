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
    <Case label="with names" note="after Summarize: the summary above, a name and a line for each">
      <div class="column"><ChatChapters chapters={storyChapters(true)} current={0} timeZone="Europe/Berlin" onchapter={() => {}} /></div>
    </Case>
    <Case label="one long agent run" note="divided by its messages, with no names">
      <div class="column"><ChatChapters chapters={storyRunChapters()} current={-1} timeZone="Europe/Berlin" onchapter={() => {}} /></div>
    </Case>
  </Cases>
</Story>

{#snippet summarize()}<button class="btn sm" type="button">Summarize</button>{/snippet}

<Story name="Summarize" asChild>
  <Cases>
    <Case label="not offered" note="the service does not annotate for this group: nothing to press">
      <div class="column"><ChatChapters chapters={storyChapters()} current={-1} timeZone="Europe/Berlin" onchapter={() => {}} /></div>
    </Case>
    <Case label="offered" note="the service annotates for the group; pressing it shows the estimate first">
      <div class="column"><ChatChapters chapters={storyChapters()} current={-1} timeZone="Europe/Berlin" {summarize} onchapter={() => {}} /></div>
    </Case>
    <Case label="done" note="named by an annotation run; nothing left to press">
      <div class="column"><ChatChapters chapters={storyChapters(true)} current={-1} timeZone="Europe/Berlin" {summarize} onchapter={() => {}} /></div>
    </Case>
  </Cases>
</Story>

<style>
  .column {
    width: 260px;
  }
</style>
