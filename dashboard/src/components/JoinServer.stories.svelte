<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import JoinServer from "./JoinServer.svelte";

const { Story } = defineMeta({
  title: "Blocks/JoinServer",
  component: JoinServer,
  args: { joined: () => {} },
});
</script>

<Story name="Join a server" />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
