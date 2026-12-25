<script lang="ts">
// The overview's "Pick up where you left off" card: the most recent chat,
// with a way into it and, when this machine can, back into its agent. The
// agent's app opens it where the server finds one (see lib/openIn.ts);
// otherwise Claude Code and Codex sessions offer their resume command. Any
// other chat offers only the chat itself.

import { createQuery } from "@tanstack/svelte-query";
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import TerminalIcon from "phosphor-svelte/lib/TerminalIcon";
import Icon from "$lib/components/Icon.svelte";
import { agoLabel } from "../lib/browse";
import { plainTitle } from "../lib/markdown";
import { appLink, mayOpenInApp, resumeCommand } from "../lib/openIn";
import { stableRead } from "../lib/queries";
import { reading } from "../lib/reading.svelte";
import { chatHref } from "../lib/route.svelte";
import type { ChatSummary } from "../lib/types";
import AgentMark from "./AgentMark.svelte";
import ChatPlace from "./ChatPlace.svelte";

let { chat, local }: { chat: ChatSummary; local: boolean } = $props();
const asked = $derived(local && mayOpenInApp(chat.agent, chat.id));
const link = createQuery(() => ({
  ...stableRead,
  enabled: asked,
  queryKey: ["open-in", chat.agent, chat.id, chat.project],
  queryFn: ({ signal }) => appLink(chat, signal),
}));
const command = $derived(local ? resumeCommand(chat.agent, chat.id) : undefined);
// Wait for the answer, so the button does not change under the pointer.
const settled = $derived(!asked || !link.isPending);
let notice = $state("");
// A chat opened earlier in this browser session reopens where it was left.
const href = $derived.by(() => {
  const position = reading.positions.find(
    (position) => position.id === chat.id && position.node === chat.machine,
  );
  return chatHref(chat.id, chat.machine, position?.message ?? "");
});

async function copy(text: string): Promise<void> {
  const folder = chat.agent === "claude-code" ? " Run it in the chat’s project folder." : "";
  try {
    await navigator.clipboard.writeText(text);
    notice = `Resume command copied.${folder}`;
  } catch {
    notice = `Copy failed. The command is ${text}`;
  }
}
</script>

<section class="resume" aria-labelledby="resume-title">
  <AgentMark agent={chat.agent} size="lg" />
  <div class="resume-t">
    <h2 id="resume-title" class="resume-h">{plainTitle(chat.title)}</h2>
    <span class="resume-m resume-w"><ChatPlace agent={chat.agent} machine={chat.machine} project={chat.project ?? ""} led />{#if chat.updatedMs !== undefined}<span>last message {agoLabel(chat.updatedMs, Date.now())}</span>{/if}</span>
    {#if notice}<span class="resume-m" role="status">{notice}</span>{/if}
  </div>
  <div class="resume-a">
    <a class="btn resume-primary" {href}>Open chat</a>
    {#if asked && link.data}
      <a class="btn" href={link.data.url} title={link.data.addsSession ? `Adds this session to the ${link.data.app} app as a new session, then opens it` : `Open this session in the ${link.data.app} app`}><Icon icon={ArrowSquareOutIcon} size={15} />Pick up in {link.data.app}</a>
    {:else if settled && command}
      <button class="btn" type="button" title={command} onclick={() => copy(command)}><Icon icon={TerminalIcon} size={15} state="strong" />Copy resume command</button>
    {/if}
  </div>
</section>

<style>
  .resume { display: flex; flex-direction: column; align-items: flex-start; gap: var(--space-16); padding: var(--space-48) var(--space-64); }
  .resume :global(.mark.lg) { width: 24px; height: 24px; box-shadow: none; }
  .resume-t { display: flex; flex-direction: column; min-width: 0; gap: var(--space-8); }
  .resume-h { font: var(--type-title); color: var(--text-strong); overflow-wrap: anywhere; }
  .resume-m { color: var(--text-faint); font: var(--type-list-sm); }
  .resume-w { display: flex; flex-wrap: wrap; gap: var(--space-8); }
  .resume-a { display: flex; flex-wrap: wrap; gap: var(--space-8); }
  .resume-primary { min-height: 36px; font: var(--type-list-strong); color: var(--on-red); background: var(--brand-red); border-radius: var(--radius-control); }
  .resume-primary:hover { color: var(--on-red); background: var(--brand-red); }
</style>
