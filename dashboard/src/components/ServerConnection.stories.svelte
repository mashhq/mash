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
<Story name="Upgrade the server first" parameters={{ data: { answers: { "/api/server": { ...connected, service: { version: "0.5.0", protocol: 1, oldest_protocol: 0, compatibility: "upgrade-service" }, problem: { kind: "schema-incompatible", retryable: false, message: "This machine runs Mash 0.6.0 (protocol 2); the service at mash.harbor.example:443 runs Mash 0.5.0 (protocol 1), which is older. Upgrade the service at mash.harbor.example:443 first, to Mash 0.6.0 or later: the service upgrades before its machines. See https://ragabond.ai/upgrades/" } } } } }} />
<Story name="Connect a machine" parameters={{ data: { answers: { "/api/server": { admin_key: false, may_change: true } } } }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} parameters={{ data: { answers: { "/api/server": connected } } }} />
