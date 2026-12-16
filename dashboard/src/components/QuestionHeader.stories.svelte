<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { storyQuestionAnswer } from "../stories/fixtures";
import QuestionHeader from "./QuestionHeader.svelte";

// The header every surface shows for an answer: how it was read, how each
// piece was made, coverage, the estimate and cost, and the saved question
// it ran.
const { Story } = defineMeta({
  title: "Blocks/QuestionHeader",
  component: QuestionHeader,
  args: { header: storyQuestionAnswer().header },
});
</script>

<Story name="Answered" />

<Story name="States" asChild>
  <Cases>
    <Case label="answered"><QuestionHeader header={storyQuestionAnswer().header} /></Case>
    <Case label="saved question"><QuestionHeader header={storyQuestionAnswer({ variant: "saved" }).header} /></Case>
    <Case label="waiting"><QuestionHeader header={storyQuestionAnswer({ variant: "waiting" }).header} /></Case>
    <Case label="proxy"><QuestionHeader header={storyQuestionAnswer({ proxy: true }).header} /></Case>
    <Case label="not modelled"><QuestionHeader header={{ ...storyQuestionAnswer().header, not_modelled: ["time spent in code review"] }} /></Case>
    <Case label="stopped at its estimate"><QuestionHeader header={{ ...storyQuestionAnswer().header, estimate: "Estimated 5,100 tokens (under one cent), at most 21,000 (about US$0.02), planning included; stopped at the estimate plus 20% with what it had" }} /></Case>
    <Case label="unanswerable"><QuestionHeader header={storyQuestionAnswer({ variant: "unanswerable" }).header} /></Case>
  </Cases>
</Story>
