<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { screen } from "storybook/test";
import { projectChoices } from "../lib/projects";
import { projectGroups, projects } from "../stories/fixtures";
import RecordMove from "./RecordMove.svelte";

// Move: a project's memories go to another project or to none, previewed
// first and confirmed against the preview.
const { Story } = defineMeta({
  title: "Blocks/RecordMove",
  component: RecordMove,
  args: {
    open: true,
    from: { key: "github.com/harbor-goods/storefront", name: "storefront" },
    choices: projectChoices(projects.projects, projectGroups),
    revision: projects.revision,
  },
});
const choose = async (userEvent: { click: (element: Element) => Promise<void> }) => {
  await userEvent.click(await screen.findByRole("combobox", { name: "Move to" }));
  await userEvent.click(await screen.findByRole("option", { name: "mobile-app" }));
  await userEvent.click(await screen.findByRole("button", { name: "Preview" }));
  await screen.findByText(/from storefront to mobile-app/);
};
</script>

<Story name="Choosing" />

<Story name="Previewed" play={async ({ userEvent }) => void (await choose(userEvent))} />

<Story
  name="Moved"
  play={async ({ userEvent }) => {
    await choose(userEvent);
    await userEvent.click(await screen.findByRole("button", { name: /^Move \d/ }));
    await screen.findByText(/Moving them back undoes it/);
  }}
/>
