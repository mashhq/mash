<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { storyBackground } from "../stories/fixtures";
import LeaveOutChat from "./LeaveOutChat.svelte";

// Under a chat's notes: leave the chat out of background annotation, or
// take that back.
const { Story } = defineMeta({
  title: "Blocks/LeaveOutChat",
  component: LeaveOutChat,
  args: { id: "invoice-run", node: "laptop", status: storyBackground() },
});
</script>

<Story name="Included" />

<Story name="States" asChild>
  <Cases>
    <Case label="included"><LeaveOutChat id="invoice-run" node="laptop" status={storyBackground()} /></Case>
    <Case label="left out"><LeaveOutChat id="invoice-run" node="laptop" status={storyBackground({ exclusions: [{ kind: "chat", node_id: "laptop", value: "invoice-run", label: "Fix the invoice export" }] })} /></Case>
  </Cases>
</Story>
