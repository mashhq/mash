<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { demoPlan } from "../demo/questionAnswer";
import { questionDemo } from "../demo/reportDocuments";
import SavedQuestions from "./SavedQuestions.svelte";

// The person's saved questions, methods only, with a way to put one in a
// report and to remove it.
const { Story } = defineMeta({
  title: "Blocks/SavedQuestions",
  component: SavedQuestions,
  args: { onadd: () => {} },
});

function saveTwo(): void {
  questionDemo("/api/insights/questions/save", {
    question: "Where did I get stuck this month?",
    plan: demoPlan,
  });
  questionDemo("/api/insights/questions/save", {
    question: "What tech stacks do I lean towards?",
    plan: demoPlan,
  });
}
</script>

<Story name="Empty" />
<Story name="Saved" parameters={{ data: { before: saveTwo } }} />
