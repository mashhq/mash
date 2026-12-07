<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import ChatViewSwitch from "./ChatViewSwitch.svelte";

// The switch in a chat's header between its transcript and its trace.
const { Story } = defineMeta({
  title: "Blocks/ChatViewSwitch",
  component: ChatViewSwitch,
  args: { id: "release-0-2", node: "laptop", view: "chat" },
});
</script>
<Story name="Reading the chat" />
<Story name="States" asChild>
  <Cases>
    <Case label="chat" note="the transcript is shown"><ChatViewSwitch id="release-0-2" node="laptop" view="chat" /></Case>
    <Case label="trace" note="the trace is shown"><ChatViewSwitch id="release-0-2" node="laptop" view="trace" /></Case>
  </Cases>
</Story>
