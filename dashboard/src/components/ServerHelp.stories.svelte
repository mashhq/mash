<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import ServerHelp from "./ServerHelp.svelte";

const { Story } = defineMeta({
  title: "Blocks/ServerHelp",
  component: ServerHelp,
});
</script>

<Story name="Joining" args={{ mode: "join" }} />
<Story name="Administration" args={{ mode: "admin" }} />
