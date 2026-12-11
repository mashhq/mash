<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import { isAgent } from "../lib/api";
import type { ChatsSheet } from "../lib/reflectionChats";
import { chatHref } from "../lib/route.svelte";
import ChatPlace from "./ChatPlace.svelte";

// The chats behind a mark on "Your month" as a sheet: what was picked, then
// each chat, which opens it. `chats` is null while they are read.
let {
  sheet,
  error = "",
  open = $bindable(false),
}: { sheet: ChatsSheet | null; error?: string; open?: boolean } = $props();
</script>

<Dialog.Root bind:open><Dialog.Content class="h-fit w-[min(560px,96vw)] max-h-[86vh] overflow-auto p-5" aria-describedby={undefined}>
  {#if sheet}
    <header><Dialog.Title>{sheet.title}</Dialog.Title><Dialog.Close class="btn icon" aria-label="Close"><Icon icon={XIcon} size={16} /></Dialog.Close></header>
    <p class="lede">{sheet.lede}</p>
    {#if error}<p class="lede" role="alert">{error}</p>
    {:else if sheet.chats === null}<p class="lede" role="status">Finding the chats…</p>
    {:else if sheet.chats.length === 0}<p class="lede">No chats to show.</p>
    {:else}
      <ul aria-label="Chats">
        {#each sheet.chats as chat (`${chat.node}/${chat.id}`)}
          <li>
            <a href={chatHref(chat.id, chat.node)} onclick={() => (open = false)}>{chat.title}<Icon icon={CaretRightIcon} size={13} /></a>
            <div class="where"><ChatPlace agent={isAgent(chat.agent) ? chat.agent : undefined} machine={chat.node} />{#if chat.detail}<span>{chat.detail}</span>{/if}</div>
          </li>
        {/each}
      </ul>
    {/if}
  {/if}
</Dialog.Content></Dialog.Root>

<style>
  header { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
  .lede { margin: 4px 0 12px; color: var(--text-muted); font-size: 12.5px; line-height: 1.5; }
  ul { display: grid; gap: 6px; margin: 0; padding: 0; list-style: none; }
  li { display: grid; gap: 6px; padding: 10px 12px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-well); }
  a { display: inline-flex; align-items: center; gap: 4px; min-width: 0; color: var(--text-strong); font-weight: var(--weight-label); line-height: 1.4; overflow-wrap: anywhere; text-decoration-color: var(--link-line); }
  .where { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 12px; color: var(--text-muted); font-size: 12px; }
</style>
