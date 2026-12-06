<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import type { ServerView } from "../lib/server";
import ServerConnection from "./ServerConnection.svelte";

const connected: ServerView = {
  server: "https://mash.harbor.example",
  group_id: "harbor",
  node_id: "laptop",
  admin_key: false,
  may_change: false,
};
const { Story } = defineMeta({
  title: "Blocks/ServerConnection",
  component: ServerConnection,
  args: { joinable: true },
});
</script>

<Story name="Connected" parameters={{ data: { answers: { "/api/server": connected } } }} />
<Story name="Unavailable" parameters={{ data: { answers: { "/api/server": { ...connected, problem: { kind: "io", retryable: true, message: "The Mash server could not be reached. Check the connection and try again." } } } } }} />
<Story name="Connect a machine" parameters={{ data: { answers: { "/api/server": { admin_key: false, may_change: true } } } }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} parameters={{ data: { answers: { "/api/server": connected } } }} />
