<script lang="ts">
// The chats that touched one reference, in the order they started: each its
// agent, title, machine, project and time, then how it related to the
// reference (opened, committed, edited, read, mentioned). The row leads to
// the message that shows the strongest of those, opened and marked in the
// transcript. A file's rows name its repository when the list spans more
// than one; a commit's name the SHA the chat showed.
import {
  relationWord,
  repositoryName,
  shortName,
  strongestEvidence,
  type TouchingChat,
} from "../lib/references";
import { chatHref } from "../lib/route.svelte";
import ChatRow from "./ChatRow.svelte";

let { chats }: { chats: readonly TouchingChat[] } = $props();
const repositories = $derived(
  new Set(chats.flatMap((entry) => entry.references.map((item) => item.repository))),
);
function how(entry: TouchingChat): string {
  return entry.references
    .map((item) => {
      const said = item.relations.map((relation) => relationWord(item.kind, relation)).join(", ");
      const where =
        item.kind === "commit"
          ? ` ${shortName(item.kind, item.key)}`
          : item.kind === "file" && repositories.size > 1
            ? ` in ${repositoryName(item.repository)}`
            : "";
      return `${said}${where}`;
    })
    .join(" · ");
}
</script>

<div class="card pad0 list">
  {#each chats as entry (entry.chat.machine + entry.chat.id)}
    <ChatRow chat={entry.chat} to={chatHref(entry.chat.id, entry.chat.machine, strongestEvidence(entry.references))}>
      {#snippet snippet()}{how(entry)}{/snippet}
    </ChatRow>
  {/each}
</div>
