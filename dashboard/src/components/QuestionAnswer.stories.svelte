<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { storyQuestionAnswer } from "../stories/fixtures";
import QuestionAnswer from "./QuestionAnswer.svelte";

const { Story } = defineMeta({
  title: "Blocks/QuestionAnswer",
  component: QuestionAnswer,
  args: { answer: storyQuestionAnswer() },
});
</script>

<Story name="Answered" />
<Story name="States" asChild>
  <Cases>
    <Case label="answered"><QuestionAnswer answer={storyQuestionAnswer()} /></Case>
    <Case label="clarification"><QuestionAnswer answer={storyQuestionAnswer({ variant: "clarify" })} /></Case>
    <Case label="unanswerable"><QuestionAnswer answer={storyQuestionAnswer({ variant: "unanswerable" })} /></Case>
  </Cases>
</Story>
