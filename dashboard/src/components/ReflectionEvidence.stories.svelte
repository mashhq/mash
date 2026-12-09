<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionCurrent } from "../stories/reflectionFixtures";
import ReflectionEvidence from "./ReflectionEvidence.svelte";

// The messages a claim cites, each linking to its place in the chat.
const context = reflectionCurrent.context;
const evidence = reflectionCurrent.writeup?.observations[0]?.evidence ?? [];
const { Story } = defineMeta({
  title: "Blocks/ReflectionEvidence",
  component: ReflectionEvidence,
  args: { evidence, context },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={560}>
    <Case label="quotes in known chats"><ReflectionEvidence {evidence} {context} /></Case>
    <Case label="a chat outside the month's list"><ReflectionEvidence evidence={[{ source_id: "demo", chat_id: "elsewhere", message_id: "elsewhere-0", quote: "Keep the mobile app on the same scheme." }]} {context} /></Case>
  </Cases>
</Story>
