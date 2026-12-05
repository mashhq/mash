<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import ViewingSwitcher from "./ViewingSwitcher.svelte";

const { Story } = defineMeta({
  title: "Blocks/ViewingSwitcher",
  component: ViewingSwitcher,
  args: { place: "bar" },
});
</script>
<Story name="All machines" parameters={{ data: { route: "#/search?scope=all" } }} />
<Story name="Selected machine" parameters={{ data: { route: "#/search?scope=node%3Aworkstation" } }} />
<Story name="Phone" tags={["phone"]} args={{ place: "sheet" }} globals={{ viewport: { value: "phone" } }} parameters={{ data: { route: "#/search?scope=all" } }} />
