<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { expect, within } from "storybook/test";
import { monthDefinition, type ReportDefinition } from "../lib/reportDocuments";
import ReportEditor from "./ReportEditor.svelte";

const allHistory = {
  ...monthDefinition("Europe/Berlin"),
  sections: [
    {
      type: "question",
      id: "ever",
      question: "Did I ever consider MongoDB?",
      period: "all_history",
      enabled: true,
      width: "wide",
    },
  ],
} satisfies ReportDefinition;

const { Story } = defineMeta({
  title: "Blocks/ReportEditor",
  component: ReportEditor,
  args: { timeZone: "Europe/Berlin", onsave: () => undefined, oncancel: () => undefined },
  play: async ({ canvasElement }) => {
    await expect(within(canvasElement).getByRole("heading", { name: "New report" })).toBeVisible();
  },
});
</script>

<Story name="New report" />
<Story name="New report phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="All history question" args={{ initial: allHistory }} />
<Story name="All history question phone" args={{ initial: allHistory }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
