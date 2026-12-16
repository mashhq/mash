<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { storyAnnotation, storyChatSubjects, storyChatTopics } from "../stories/fixtures";
import ChatAnnotation from "./ChatAnnotation.svelte";

// Beside a chat: the notes a model wrote of it, each leading to the message
// it rests on. With none and no way to annotate, nothing is shown at all.
// Where the dashboard takes the person's decisions each note has a menu to
// correct it, and the notes as a whole can be marked wrong. A topic shows
// the broader topics it was grouped under, once an annotation run grouped
// it.
const href = (message: string) => `#/chat/sign-in-tokens?message=${message}`;
const { Story } = defineMeta({
  title: "Blocks/ChatAnnotation",
  component: ChatAnnotation,
  args: { annotation: storyAnnotation(), open: true, messageHref: href },
});
</script>

{#snippet annotate()}<button class="btn sm" type="button">Annotate</button>{/snippet}

<Story name="Open" />

<Story name="With its topics and subjects" args={{ topics: storyChatTopics(), subjects: storyChatSubjects() }} />

<Story name="Correcting the outcome" args={{ oncorrect: () => {}, menu: 1 }} />

<Story name="Removing a snag" args={{ oncorrect: () => {}, menu: 2 }} />

<Story name="Marking them wrong" args={{ oncorrect: () => {}, menu: "notes" }} />

<Story name="States" asChild>
  <Cases>
    <Case label="closed" note="one quiet line"><div class="column"><ChatAnnotation annotation={storyAnnotation()} messageHref={href} /></div></Case>
    <Case label="stale" note="the chat changed since"><div class="column"><ChatAnnotation annotation={storyAnnotation({ state: "stale" })} messageHref={href} /></div></Case>
    <Case label="failed"><div class="column"><ChatAnnotation annotation={storyAnnotation({ state: "failed", facts: [], reason: "The reply did not pass Mash's checks after one correction." })} messageHref={href} /></div></Case>
    <Case label="excluded"><div class="column"><ChatAnnotation annotation={storyAnnotation({ state: "excluded", facts: [], reason: "The chat has no dialogue from the person." })} messageHref={href} /></div></Case>
    <Case label="correctable" note="each note's menu shows on hover"><div class="column"><ChatAnnotation annotation={storyAnnotation()} open messageHref={href} oncorrect={() => {}} /></div></Case>
    <Case label="corrected by you" note="the outcome changed, a snag removed"><div class="column"><ChatAnnotation annotation={storyAnnotation({ source: "person", facts: storyAnnotation().facts.filter((fact) => fact.claim.facet !== "friction").map((fact) => (fact.claim.facet === "outcome" ? { ...fact, claim: { facet: "outcome", value: "partly" } } : fact)) })} messageHref={href} /></div></Case>
    <Case label="written by the earlier annotator" note="from excerpts, before notes by chapter"><div class="column"><ChatAnnotation annotation={storyAnnotation({ annotator_version: 1, facts: storyAnnotation().facts.filter((fact) => fact.claim.facet !== "topic") })} messageHref={href} /></div></Case>
    <Case label="marked wrong"><div class="column"><ChatAnnotation annotation={storyAnnotation({ state: "excluded", source: "person", facts: [], reason: "You marked these notes wrong." })} messageHref={href} /></div></Case>
    <Case label="correction refused" note="the notes changed since the page read them"><div class="column"><ChatAnnotation annotation={storyAnnotation()} messageHref={href} oncorrect={() => {}} failure="The notes changed since this page read them; nothing was changed." /></div></Case>
    <Case label="not annotated, offered" note="annotation is set up for the group"><div class="column"><ChatAnnotation annotation={undefined} messageHref={href} action={annotate} /></div></Case>
  </Cases>
</Story>

<style>
  .column {
    width: 300px;
  }
</style>
