<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionCurrent } from "../stories/reflectionFixtures";
import ReflectionQuestions from "./ReflectionQuestions.svelte";

// "A moment to reflect": questions that open a prefilled chat in an agent.
const questions = reflectionCurrent.writeup?.questions ?? [];
const { Story } = defineMeta({
  title: "Blocks/ReflectionQuestions",
  component: ReflectionQuestions,
  args: { questions },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={480}>
    <Case label="closed"><ReflectionQuestions {questions} /></Case>
    <Case label="one open with its prompt"><ReflectionQuestions {questions} opened={0} /></Case>
    <Case label="written before icons, with no model to match them: the section's plain glyph"><ReflectionQuestions questions={questions.map((item) => ({ ...item, icon: null }))} /></Case>
  </Cases>
</Story>
