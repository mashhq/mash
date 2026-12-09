<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { topicShares } from "../lib/reflection";
import { contextFacts } from "../lib/reflectionFacts";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionCurrent, reflectionSqlFacts } from "../stories/reflectionFixtures";
import ReflectionTopics from "./ReflectionTopics.svelte";

// What the month went to: named topics once written, repositories before.
const facts = contextFacts(reflectionCurrent.context);
const topics = reflectionCurrent.writeup
  ? topicShares(reflectionCurrent.context, reflectionCurrent.writeup)
  : null;
const { Story } = defineMeta({
  title: "Blocks/ReflectionTopics",
  component: ReflectionTopics,
  args: { topics, facts },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={640}>
    <Case label="written: topics with share and repository"><ReflectionTopics {topics} {facts} /></Case>
    <Case label="not written: repositories"><ReflectionTopics topics={null} {facts} /></Case>
    <Case label="by agent and machine open"><ReflectionTopics topics={null} facts={reflectionSqlFacts} breakdown /></Case>
    <Case label="no chats"><ReflectionTopics topics={null} facts={{ ...reflectionSqlFacts, repositories: [], agents: [], machines: [] }} /></Case>
  </Cases>
</Story>

<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ breakdown: true }} />
