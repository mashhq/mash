<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import Icon from "$lib/components/Icon.svelte";
import { isAgent } from "../lib/api";
import { type Evidence, findChat, type ReflectionContext } from "../lib/reflection";
import { chatHref } from "../lib/route.svelte";
import ChatPlace from "./ChatPlace.svelte";

// The messages a reflection's claim cites: each quote, where it was said,
// and the way to the message in its chat.
let { evidence, context }: { evidence: readonly Evidence[]; context: ReflectionContext } = $props();
</script>

<ul class="evidence">
  {#each evidence as item (`${item.source_id}/${item.message_id}`)}
    {@const chat = findChat(context, item)}
    <li>
      <blockquote>“{item.quote}”</blockquote>
      <div class="where">
        <ChatPlace agent={chat && isAgent(chat.agent) ? chat.agent : undefined} machine={chat?.machine ?? ""} />
        <a href={chatHref(item.chat_id, chat?.machine ?? "", item.message_id)}>{chat?.title ?? "Open the chat"}<Icon icon={CaretRightIcon} size={13} /></a>
      </div>
    </li>
  {/each}
</ul>

<style>
  .evidence { display: grid; gap: 8px; margin: 0; padding: 0; list-style: none; }
  li { display: grid; gap: 8px; padding: 12px 14px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-well); }
  blockquote { margin: 0; color: var(--text-body); font-size: 13.5px; line-height: 1.5; overflow-wrap: anywhere; }
  .where { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 12px; font-size: 12px; color: var(--text-muted); }
  a { display: inline-flex; align-items: center; gap: 4px; min-width: 0; color: var(--text-body); text-decoration-color: var(--link-line); }
</style>
