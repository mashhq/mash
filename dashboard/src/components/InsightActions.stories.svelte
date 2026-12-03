<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { instructionFinding } from "../stories/fixtures";
import InsightActions from "./InsightActions.svelte";

const { Story } = defineMeta({
  title: "Blocks/InsightActions",
  component: InsightActions,
  args: instructionFinding,
});
function openDraft(name: string) {
  return async ({ canvasElement }: { canvasElement: HTMLElement }) => {
    const button = [...canvasElement.querySelectorAll("button")].find(
      (item) => item.textContent?.trim() === name,
    );
    button?.click();
  };
}
</script>
<Story name="Actions" />
<Story name="Memory handoff" play={openDraft("Prepare memory handoff")} />
<Story name="Skill draft" play={openDraft("Draft skill")} />
<Story name="No evidence" args={{ evidence: [] }} />
