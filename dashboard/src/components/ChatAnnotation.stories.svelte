<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { storyAnnotation } from "../stories/fixtures";
import ChatAnnotation from "./ChatAnnotation.svelte";

// Beside a chat: the notes a model wrote of it, each leading to the message
// it rests on. With none and no way to annotate, nothing is shown at all.
const href = (message: string) => `#/chat/sign-in-tokens?message=${message}`;
const { Story } = defineMeta({
  title: "Blocks/ChatAnnotation",
  component: ChatAnnotation,
  args: { annotation: storyAnnotation(), open: true, messageHref: href },
});
</script>

{#snippet annotate()}<button class="btn sm" type="button">Annotate</button>{/snippet}

<Story name="Open" />

<Story name="States" asChild>
  <Cases>
    <Case label="closed" note="one quiet line"><div class="column"><ChatAnnotation annotation={storyAnnotation()} messageHref={href} /></div></Case>
    <Case label="stale" note="the chat changed since"><div class="column"><ChatAnnotation annotation={storyAnnotation({ state: "stale" })} messageHref={href} /></div></Case>
    <Case label="failed"><div class="column"><ChatAnnotation annotation={storyAnnotation({ state: "failed", facts: [], reason: "The reply did not pass Mash's checks after one correction." })} messageHref={href} /></div></Case>
    <Case label="excluded"><div class="column"><ChatAnnotation annotation={storyAnnotation({ state: "excluded", facts: [], reason: "The chat has no dialogue from the person." })} messageHref={href} /></div></Case>
    <Case label="not annotated, offered" note="annotation is set up for the group"><div class="column"><ChatAnnotation annotation={undefined} messageHref={href} action={annotate} /></div></Case>
  </Cases>
</Story>

<style>
  .column {
    width: 300px;
  }
</style>
