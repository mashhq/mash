<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import QuestionProgress from "./QuestionProgress.svelte";

const { Story } = defineMeta({
  title: "Blocks/QuestionProgress",
  component: QuestionProgress,
  args: { progress: { phase: "looking", lookups: 2 } },
});
</script>

<Story name="States" asChild>
  <Cases>
    <Case label="reading"><QuestionProgress progress={{ phase: "looking", lookups: 2 }} /></Case>
    <Case label="answering"><QuestionProgress progress={{ phase: "answering", lookups: 2 }} /></Case>
  </Cases>
</Story>
