<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import type { QuestionProgress as Progress } from "../lib/questionProgress";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { storyQuestionAnswer } from "../stories/fixtures";
import QuestionProgress from "./QuestionProgress.svelte";

const progress: Progress = {
  phase: "running",
  interpretation: "Decisions about the demo project",
  steps: [
    { id: "notes", method: "memory", state: { state: "finished", result: "done" } },
    { id: "counts", method: "measure", state: { state: "running" } },
    { id: "claims", method: "extract", state: { state: "queued" } },
  ],
  parts: [],
};
const { Story } = defineMeta({
  title: "Blocks/QuestionProgress",
  component: QuestionProgress,
  args: { progress },
});
</script>

<Story name="States" asChild>
  <Cases>
    <Case label="planning"><QuestionProgress progress={{ phase: "planning", interpretation: "", steps: [], parts: [] }} /></Case>
    <Case label="running"><QuestionProgress {progress} /></Case>
    <Case label="writing"><QuestionProgress progress={{ ...progress, phase: "writing", parts: storyQuestionAnswer().parts }} /></Case>
    <Case label="correction"><QuestionProgress progress={{ ...progress, phase: "writing", parts: [] }} /></Case>
    <Case label="finished"><QuestionProgress progress={{ ...progress, phase: "finished", parts: storyQuestionAnswer().parts }} /></Case>
    <Case label="failed"><QuestionProgress progress={{ ...progress, phase: "failed", parts: [] }} /></Case>
  </Cases>
</Story>
