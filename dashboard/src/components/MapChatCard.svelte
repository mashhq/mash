<script lang="ts">
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import type { MapChat } from "../lib/clusterMap";

// The chat selected on a cluster map, drawn over the map's corner: its group,
// its title and the way into it.
let {
  chat,
  unit,
  color,
  ongroup,
  onclear,
  width = $bindable(0),
  height = $bindable(0),
}: {
  chat: MapChat;
  unit: "chat" | "turn";
  /** The group's colour, as a theme role. */
  color: string;
  /** Show everything in the chat's group; without it the group is only named. */
  ongroup?: ((group: string) => void) | null | undefined;
  onclear: () => void;
  /** The card's size, which the map's group names keep clear of. */
  width?: number;
  height?: number;
} = $props();
const details = $derived(
  [
    chat.project?.split("/").filter(Boolean).at(-1),
    chat.updated === null ? null : new Date(chat.updated).toLocaleDateString(),
    chat.turn ? `Turn ${chat.turn}` : null,
  ]
    .filter(Boolean)
    .join(" · "),
);
</script>

<aside class="chat" aria-label={`Selected ${unit}`} data-map-ui bind:clientWidth={width} bind:clientHeight={height}>
  <div class="chat-head">{#if ongroup}<button class="group" type="button" onclick={() => ongroup(chat.group)}><i style:background={color}></i><span>{chat.label}</span></button>{:else}<span class="group"><i style:background={color}></i><span>{chat.label}</span></span>{/if}<button class="btn sm icon" type="button" aria-label="Clear the selection" onclick={onclear}><Icon icon={XIcon} size={14} /></button></div>
  <strong>{chat.title}</strong>
  {#if details}<p>{details}</p>{/if}
  <div class="chat-acts"><a class="btn sm p" href={chat.href}>Open {unit}<Icon icon={ArrowSquareOutIcon} size={14} state="strong" /></a>{#if ongroup}<button class="btn sm" type="button" onclick={() => ongroup(chat.group)}>View group</button>{/if}</div>
</aside>

<style>
  .chat { position: absolute; left: 10px; bottom: 10px; display: grid; gap: 8px; width: min(340px, calc(100% - 20px)); padding: 12px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-raised); box-shadow: var(--shadow-float); user-select: text; -webkit-user-select: text; cursor: auto; }
  .chat-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .group { display: flex; align-items: center; gap: 7px; min-width: 0; padding: 0; border: 0; background: none; color: var(--text-muted); font: inherit; font-size: 12px; text-align: left; }
  button.group { cursor: pointer; }
  .group span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  button.group:hover { color: var(--text-strong); }
  i { flex-shrink: 0; width: 8px; height: 8px; border-radius: var(--radius-round); }
  .chat > strong { color: var(--text-strong); font-size: 14px; line-height: 1.4; overflow: hidden; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 3; line-clamp: 3; overflow-wrap: anywhere; }
  .chat p { margin: 0; color: var(--text-muted); font-size: 12px; overflow-wrap: anywhere; }
  .chat-acts { display: flex; flex-wrap: wrap; gap: 6px; }
  .chat-acts a { text-decoration: none; }
</style>
