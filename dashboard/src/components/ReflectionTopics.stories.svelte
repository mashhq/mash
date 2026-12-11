<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { topicsOf } from "../lib/reflection";
import { contextFacts } from "../lib/reflectionFacts";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionCurrent, reflectionSqlFacts } from "../stories/reflectionFixtures";
import ReflectionTopics from "./ReflectionTopics.svelte";

// What the month went to: named topics once written, repositories before.
const context = reflectionCurrent.context;
const facts = contextFacts(context);
const topics = reflectionCurrent.writeup
  ? topicsOf(reflectionCurrent.context, reflectionCurrent.writeup)
  : null;
// A month spread over twelve repositories, most of them under one percent.
const spread = [0.34, 0.22, 0.14, 0.1, 0.07, 0.05, 0.03, 0.02, 0.01, 0.008, 0.006, 0.006].map(
  (share, index) => ({ name: `demo/project-${index + 1}`, share }),
);
const many = { ...facts, repositories: spread };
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
    <Case label="written, with the month's chats: each row opens its chats"><ReflectionTopics {topics} {facts} {context} /></Case>
    <Case label="written before icons, with no model to match them: the plain glyph"><ReflectionTopics topics={topics?.map((topic) => ({ ...topic, icon: null })) ?? null} {facts} /></Case>
    <Case label="not written: repositories"><ReflectionTopics topics={null} {facts} /></Case>
    <Case label="not written, with the month's chats: each repository opens its chats"><ReflectionTopics topics={null} {facts} {context} /></Case>
    <Case label="not written: twelve repositories, six shown and Other"><ReflectionTopics topics={null} facts={many} /></Case>
    <Case label="by agent and machine open"><ReflectionTopics topics={null} facts={reflectionSqlFacts} breakdown /></Case>
    <Case label="no chats"><ReflectionTopics topics={null} facts={{ ...reflectionSqlFacts, repositories: [], agents: [], machines: [] }} /></Case>
  </Cases>
</Story>

<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ breakdown: true }} />
