<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import MashyProgress from "./MashyProgress.svelte";

const { Story } = defineMeta({
  title: "Blocks/MashyProgress",
  component: MashyProgress,
  args: { progress: null },
});
</script>

<Story name="Searching" />
<Story name="Question" args={{ progress: { phase: "running", interpretation: "Find the demo project's decisions", steps: [], parts: [] } }} />
