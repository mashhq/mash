<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { storyQuestionAnswer } from "../stories/fixtures";
import QuestionAnswer from "./QuestionAnswer.svelte";

// The answer to a report's own question: cited parts, how each rung was
// made, what the notes cover, and the steps behind a fold.
const { Story } = defineMeta({
  title: "Blocks/QuestionAnswer",
  component: QuestionAnswer,
  args: { answer: storyQuestionAnswer(), onapprove: () => {} },
});
</script>

<Story name="Answered" />

<Story name="States" asChild>
  <Cases>
    <Case label="answered" note="parts cite their messages; the notes cover some chats"><QuestionAnswer answer={storyQuestionAnswer()} /></Case>
    <Case label="waiting" note="reading chats waits for the person's approval of the estimate"><QuestionAnswer answer={storyQuestionAnswer({ waiting: true })} onapprove={() => {}} /></Case>
    <Case label="approving"><QuestionAnswer answer={storyQuestionAnswer({ waiting: true })} approving onapprove={() => {}} /></Case>
    <Case label="stale" note="history changed since it was answered"><QuestionAnswer answer={storyQuestionAnswer()} stale /></Case>
    <Case label="reused"><QuestionAnswer answer={{ ...storyQuestionAnswer(), reused: true }} /></Case>
    <Case label="proxy" note="a measure that stands in for what was asked"><QuestionAnswer answer={storyQuestionAnswer({ proxy: true })} /></Case>
    <Case label="nothing found"><QuestionAnswer answer={{ ...storyQuestionAnswer(), parts: [], unrecorded: ["Time spent in meetings."] }} /></Case>
  </Cases>
</Story>
