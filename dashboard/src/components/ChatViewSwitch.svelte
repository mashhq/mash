<script lang="ts">
import ChartBarHorizontalIcon from "phosphor-svelte/lib/ChartBarHorizontalIcon";
import ChatTextIcon from "phosphor-svelte/lib/ChatTextIcon";
import Icon from "$lib/components/Icon.svelte";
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
  view: "chat" | "trace";
} = $props();
</script>

<ToggleGroup.Root
  type="single"
  aria-label="Chat view"
  value={view}
  onValueChange={(next) => {
    if (next === "trace") navigate(traceHref(id, node, message));
    else if (next === "chat") navigate(chatHref(id, node, message));
  }}
>
  <ToggleGroup.Item value="chat" class="inline-flex items-center gap-1.5"><Icon icon={ChatTextIcon} size={15} state={view === "chat" ? "on" : "rest"} />Chat</ToggleGroup.Item>
  <ToggleGroup.Item value="trace" class="inline-flex items-center gap-1.5"><Icon icon={ChartBarHorizontalIcon} size={15} state={view === "trace" ? "on" : "rest"} />Trace</ToggleGroup.Item>
</ToggleGroup.Root>
