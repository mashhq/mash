<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import ReportEditor from "./ReportEditor.svelte";

const { Story } = defineMeta({
  title: "Blocks/ReportEditor",
  component: ReportEditor,
  args: { timeZone: "Europe/Berlin", onsave: () => undefined, oncancel: () => undefined },
});
</script>

<Story name="New report" />
<Story name="New report phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
