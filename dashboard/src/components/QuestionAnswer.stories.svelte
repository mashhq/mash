<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { storyQuestionAnswer } from "../stories/fixtures";
import QuestionAnswer from "./QuestionAnswer.svelte";

// The answer to a report's own question: the header, cited parts, other
// readings, the budget to approve before chats are read, and the steps
// behind a fold.
const { Story } = defineMeta({
  title: "Blocks/QuestionAnswer",
  component: QuestionAnswer,
  args: {
    answer: storyQuestionAnswer(),
    onapprove: () => {},
    onalternative: () => {},
    onsave: () => {},
    onwrong: () => {},
  },
});
</script>

<Story name="Answered" />

<Story name="States" asChild>
  <Cases>
    <Case label="answered" note="cited parts, other readings, save and wrong"><QuestionAnswer answer={storyQuestionAnswer()} onalternative={() => {}} onsave={() => {}} onwrong={() => {}} /></Case>
    <Case label="waiting" note="reading chats waits for the person's approval of a budget"><QuestionAnswer answer={storyQuestionAnswer({ variant: "waiting" })} onapprove={() => {}} /></Case>
    <Case label="reading"><QuestionAnswer answer={storyQuestionAnswer({ variant: "waiting" })} busy onapprove={() => {}} /></Case>
    <Case label="saved question" note="a saved method run with only its slots filled"><QuestionAnswer answer={storyQuestionAnswer({ variant: "saved" })} /></Case>
    <Case label="saved just now"><QuestionAnswer answer={storyQuestionAnswer()} saved onsave={() => {}} /></Case>
    <Case label="proxy" note="a measure that stands in for what was asked"><QuestionAnswer answer={storyQuestionAnswer({ proxy: true })} /></Case>
    <Case label="unanswerable" note="why, and nearer questions"><QuestionAnswer answer={storyQuestionAnswer({ variant: "unanswerable" })} /></Case>
    <Case label="nothing found"><QuestionAnswer answer={{ ...storyQuestionAnswer(), parts: [], annotate: null, unrecorded: ["Time spent in meetings."] }} /></Case>
  </Cases>
</Story>
