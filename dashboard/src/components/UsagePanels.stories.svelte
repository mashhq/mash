<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { expect, fn, userEvent, within } from "storybook/test";
import { usageResults } from "../stories/fixtures";
import UsagePanels from "./UsagePanels.svelte";

const { Story } = defineMeta({
  title: "Blocks/UsagePanels",
  component: UsagePanels,
  args: { question: "usage", result: usageResults.usage, onfilter: fn() },
});

const missingTimings = {
  ...usageResults.turns,
  rows: [
    ["codex", 12, 0, null, null],
    ["claude-code", 8, 0, null, null],
  ],
};
const manyModels = {
  ...usageResults.models,
  rows: [
    ...Array.from({ length: 25 }, (_, index) => [
      `Sample model ${index + 1}`,
      "codex",
      50 - index,
      false,
    ]),
    ["Unknown model", "codex", 3, true],
  ],
};
const manyTools = {
  ...usageResults.tools,
  rows: Array.from({ length: 25 }, (_, index) => [
    "Sample project",
    `Tool ${index + 1}`,
    10,
    8,
    index * 10,
    index * 12,
  ]),
};
</script>

<Story name="Linked prompting" args={{ sessions: usageResults.sessions }} />
<Story name="Phone" args={{ sessions: usageResults.sessions }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Models" args={{ question: "models", result: usageResults.models }} />
<Story name="Many models" args={{ question: "models", result: manyModels }} />
<Story name="Response length" args={{ question: "responses", result: usageResults.responses }} />
<Story name="Turn spans" args={{ question: "turns", result: usageResults.turns }} />
<Story name="Sessions" args={{ question: "sessions", result: usageResults.sessions }} />
<Story name="Tool durations" args={{ question: "tools", result: usageResults.tools }} />
<Story name="Many tools" args={{ question: "tools", result: manyTools }} />
<Story name="Missing duration measurements" args={{ question: "turns", result: missingTimings }} />
<Story name="Empty" args={{ result: { ...usageResults.usage, rows: [] } }} />
<Story name="Keyboard filter" play={async ({ canvasElement, args }) => {
  const section = within(canvasElement).getByRole("region", { name: "By agent" });
  await userEvent.click(within(section).getByText("Inspect chart values"));
  const button = within(section).getAllByRole("button")[0];
  if (!button) throw new Error("Missing agent filter");
  button.focus();
  await userEvent.keyboard("{Enter}");
  await expect(args.onfilter).toHaveBeenCalledWith({ agent: expect.any(String) });
}} />
