<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { projects } from "../stories/fixtures";
import ProjectDetach from "./ProjectDetach.svelte";

// Detach: an address or a folder stands alone again; nothing is deleted.
const { Story } = defineMeta({
  title: "Blocks/ProjectDetach",
  component: ProjectDetach,
  args: {
    open: true,
    name: "storefront",
    choices: [{ kind: "repository", address: "github.com/sam/storefront" }],
    revision: projects.revision,
  },
});
</script>

<Story name="One to confirm" />

<Story
  name="Several to choose from"
  args={{
    name: "Runbooks",
    choices: [
      { kind: "folder", node_id: "laptop", path: "/home/sam/notes/runbooks" },
      { kind: "repository", address: "github.com/sam/runbooks" },
    ],
  }}
/>
