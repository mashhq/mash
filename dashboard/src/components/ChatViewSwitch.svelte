<script lang="ts">
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { navigate } from "../lib/navigation";
import { chatHref, traceHref } from "../lib/route.svelte";

// The two ways to look at one chat: what was said, and where its time went.
// Each is an address of its own, so either can be linked and the browser's
// back button returns to the other.
let {
  id,
  node,
  message = "",
  view,
}: {
  id: string;
  node: string;
  /** Where the transcript opens when the reader returns to it. */
  message?: string;
  view: "chat" | "trace" | "memory";
} = $props();
</script>

<ToggleGroup.Root
  type="single"
  aria-label="Chat view"
  class="chat-view-tabs"
  value={view}
  onValueChange={(next) => {
    if (next === "trace") navigate(traceHref(id, node, message));
    else if (next === "chat") navigate(chatHref(id, node, message));
    else if (next === "memory") navigate(chatHref(id, node, message) + "&view=memory");
  }}
>
  <ToggleGroup.Item value="chat">Chat</ToggleGroup.Item>
  <ToggleGroup.Item value="trace">Trace</ToggleGroup.Item>
  <ToggleGroup.Item value="memory">Memory</ToggleGroup.Item>
</ToggleGroup.Root>

<style>
  :global(.chat-view-tabs [role="radio"]) {
    position: relative;
    color: var(--text-muted);
    font: var(--type-list);
  }
  :global(.chat-view-tabs [role="radio"][aria-checked="true"]) {
    color: var(--text-strong);
    font: var(--type-list-strong);
    background: transparent;
  }
  :global(.chat-view-tabs [role="radio"][aria-checked="true"])::after {
    content: "";
    position: absolute;
    inset: auto var(--space-8) 0;
    height: 2px;
    background: var(--brand-red);
  }
</style>
