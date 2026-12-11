<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { catalog, note, recordOf, revised } from "../stories/fixtures";
import MemoryResults from "./MemoryResults.svelte";

// "From memory" on the search page: the saved memories a search found, each
// with the words it rests on and why it was found.
const decision = recordOf("decision");
const preference = recordOf("preference");
const inStatement = { ...decision, matched: ["statement"] as const };
const inReason = { ...preference, matched: ["rationale"] as const };
const inQuote = { ...decision, matched: ["quote"] as const };
const inAll = { ...note(), matched: ["statement", "rationale", "quote"] as const };
const memoryHref = "#/records?q=tokens";

const { Story } = defineMeta({
  title: "Blocks/MemoryResults",
  component: MemoryResults,
  args: { records: [inStatement], chats: catalog.all, query: "tokens", memoryHref },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={640}>
    <Case label="one hit" note="found by its statement"><MemoryResults records={[inStatement]} chats={catalog.all} query="tokens" {memoryHref} /></Case>
    <Case label="three hits" note="of five; the rest are on the memory page">
      <MemoryResults records={[inStatement, inReason, inAll, inQuote, inReason]} chats={catalog.all} query="tokens the" {memoryHref} />
    </Case>
    <Case label="a quote match" note="found only by the words it cites"><MemoryResults records={[inQuote]} chats={catalog.all} query="scheme" {memoryHref} /></Case>
    <Case label="a stale record" note="its source changed, and another memory contradicts it">
      <MemoryResults records={[revised(inStatement, { evidenceCurrent: false }, { conflicted: true })]} chats={catalog.all} query="tokens" {memoryHref} />
    </Case>
    <Case label="unconfirmed, on another machine" note="its chat is not in view">
      <MemoryResults records={[revised(inStatement, { review: "candidate" }, { node: "workstation" })]} chats={[]} query="tokens" {memoryHref} />
    </Case>
    <Case label="nothing" note="renders nothing"><MemoryResults records={[]} chats={catalog.all} query="tokens" {memoryHref} /></Case>
  </Cases>
</Story>

<Story name="On a phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
