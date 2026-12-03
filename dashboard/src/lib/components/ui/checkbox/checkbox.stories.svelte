<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Checkbox from "./checkbox.svelte";

const { Story } = defineMeta({
  title: "Kit/Checkbox",
  component: Checkbox,
  args: { "aria-label": "Select chat" },
});
</script>
<Story name="Unchecked" />
<Story name="Checked" args={{ checked: true }} />
<Story name="Mixed" args={{ indeterminate: true }} />
<Story name="Disabled" args={{ disabled: true }} />
