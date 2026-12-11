<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { severalSetup } from "../stories/health";
import Narrow from "../stories/Narrow.svelte";
import AgentChecks from "./AgentChecks.svelte";

// Each agent's setup check by check, as an agent setup's Details shows it:
// fine, needing something, and only verifiable by the agent.
const { Story } = defineMeta({ title: "Blocks/AgentChecks", component: AgentChecks });
</script>

<Story name="Several agents" asChild>
  <Narrow width={560}><AgentChecks setup={severalSetup} /></Narrow>
</Story>
