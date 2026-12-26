<script lang="ts">
import CopyIcon from "phosphor-svelte/lib/CopyIcon";
import FileCodeIcon from "phosphor-svelte/lib/FileCodeIcon";
import FileTextIcon from "phosphor-svelte/lib/FileTextIcon";
import GraphIcon from "phosphor-svelte/lib/GraphIcon";
import LinkSimpleHorizontalIcon from "phosphor-svelte/lib/LinkSimpleHorizontalIcon";
import MagnifyingGlassIcon from "phosphor-svelte/lib/MagnifyingGlassIcon";
import PrinterIcon from "phosphor-svelte/lib/PrinterIcon";
import SidebarSimpleIcon from "phosphor-svelte/lib/SidebarSimpleIcon";
import Icon from "$lib/components/Icon.svelte";
import * as DropdownMenu from "$lib/components/ui/dropdown-menu";
import { Tip } from "$lib/components/ui/tooltip";
import { agentInfo } from "../lib/agents";
import { whenLabel } from "../lib/browse";
import type { ExportFormat } from "../lib/export";
import { graphHref } from "../lib/graph";
import { plainTitle } from "../lib/markdown";
import { agentHref, machineHref, projectHref, traceHref } from "../lib/route.svelte";
import { shareLink } from "../lib/shareLink";
import type { ChatSummary } from "../lib/types";
import AgentMark from "./AgentMark.svelte";
import ChatPhoneBar from "./ChatPhoneBar.svelte";
import ChatViewSwitch from "./ChatViewSwitch.svelte";
import OpenInAgent from "./OpenInAgent.svelte";
import SubagentOrigin from "./SubagentOrigin.svelte";
import SubagentState from "./SubagentState.svelte";

// A chat's header: where it came from when it is a subagent, its title, a
// quiet line naming its agent, machine, project folder, length and age, and
// the actions on the whole chat. On a phone a bar of its own leads it, with
// the way back and a menu, and two wide buttons follow the title.
let {
  memoryView = false,
  id,
  node,
  message,
  href,
  chat,
  all,
  machine,
  total,
  local,
  phone,
  sessionsShown,
  findOpen,
  exportOpen = $bindable(),
  canExport,
  ontogglesessions,
  onfind,
  oncopy,
  onexport,
  onnotice,
}: {
  memoryView?: boolean;
  id: string;
  /** The machine and the message being read, which the trace returns to. */
  node: string;
  message: string;
  /** The chat's own address in the dashboard, which Copy link shares. */
  href: string;
  chat: ChatSummary | undefined;
  all: readonly ChatSummary[];
  /** The machine the chat is read from, named when the chat is not listed. */
  machine: string;
  total: number | undefined;
  /** Whether the chat ran on this machine, so its agent can open it here. */
  local: boolean;
  phone: boolean;
  sessionsShown: boolean;
  findOpen: boolean;
  exportOpen: boolean;
  canExport: boolean;
  ontogglesessions: () => void;
  onfind: () => void;
  oncopy: () => void;
  onexport: (format: ExportFormat) => void;
  onnotice: (text: string) => void;
} = $props();
const now = Date.now();
// A project folder in a home directory reads as ~/…, as a shell prints it.
const folder = $derived(
  chat?.project.replace(
    /^(?:\/home|\/Users)\/[^/]+(?=\/|$)|^[A-Za-z]:\\Users\\[^\\]+(?=\\|$)/,
    "~",
  ),
);
async function copyLink(): Promise<void> {
  try {
    await navigator.clipboard.writeText(shareLink(href, `${location.origin}${location.pathname}`));
    onnotice("Copied the link to this chat.");
  } catch {
    onnotice("Couldn’t copy the link to this chat.");
  }
}
const age = $derived.by(() => {
  const label = whenLabel(chat?.updatedMs, now);
  return /^\d+[mhd]$/.test(label) ? `${label} ago` : label;
});
</script>

<header class="chat-h">
  {#if phone}<ChatPhoneBar {sessionsShown} {findOpen} {canExport} {ontogglesessions} {onfind} {oncopy} {onexport} />{/if}
  {#if chat}<SubagentOrigin {chat} {all} />{/if}
  <div class="ch-top">
    <div class="ch-title">
      {#if chat}<AgentMark agent={chat.agent} />{/if}
      <h1 class="h1">{chat ? plainTitle(chat.title) : `Chat ${id.slice(-8)}`}</h1>
    </div>
    {#if !phone}
    <div class="acts">
        <DropdownMenu.Root bind:open={exportOpen}>
          <DropdownMenu.Trigger class="chat-overflow" aria-label="Chat actions"><span class="overflow-glyph" aria-hidden="true"></span></DropdownMenu.Trigger>
          <DropdownMenu.ContentStatic class="right-0 w-[210px]" aria-label="Chat actions">
            <DropdownMenu.Item onSelect={onfind}><Icon icon={MagnifyingGlassIcon} size={15} />Find in chat</DropdownMenu.Item>
            <DropdownMenu.Item onSelect={oncopy}><Icon icon={CopyIcon} size={15} />Copy session ID</DropdownMenu.Item>
            <DropdownMenu.Item onSelect={() => { location.hash = traceHref(id, node, message); }}><Icon icon={GraphIcon} size={15} />Trace detail</DropdownMenu.Item>
            <DropdownMenu.Item disabled={!canExport} onSelect={() => onexport("pdf")}><Icon icon={PrinterIcon} size={15} />Export to PDF</DropdownMenu.Item>
            <DropdownMenu.Item disabled={!canExport} onSelect={() => onexport("html")}><Icon icon={FileCodeIcon} size={15} />Export to HTML</DropdownMenu.Item>
            <DropdownMenu.Item disabled={!canExport} onSelect={() => onexport("markdown")}><Icon icon={FileTextIcon} size={15} />Export to Markdown</DropdownMenu.Item>
          </DropdownMenu.ContentStatic>
        </DropdownMenu.Root>
    </div>
    {/if}
  </div>
  <div class="mts chat-m">
    {#if chat}
      <a class="ch-a" href={agentHref(chat.agent)}>{agentInfo(chat.agent).name}</a>
      <a class="ch-a" href={machineHref(chat.machine)}>{chat.machine}</a>
      {#if chat.project}<a class="ch-a" href={projectHref(chat.projectKey || chat.project)} title={chat.project}>{folder}</a>{/if}
      <a class="ch-a" href={graphHref({ kind: "chat", scope: chat.machine, key: id })} title="Explore what this chat links to"><Icon icon={GraphIcon} size={13} />Links</a>
      <SubagentState {chat} />
    {:else}<span class="mtx">{machine}</span>{/if}
    {#if total}<span class="mtx">{total.toLocaleString()} message{total === 1 ? "" : "s"}</span>{/if}
    {#if chat?.updatedMs !== undefined}<span class="mtx" class:ch-age={!!total}>{age}</span>{/if}
    {#if !phone}
      <Tip text="{sessionsShown ? 'Hide' : 'Show'} session list">{#snippet children(tip)}<button {...tip} class="btn icon" type="button" aria-pressed={sessionsShown} aria-label="{sessionsShown ? 'Hide' : 'Show'} session list" onclick={ontogglesessions}><Icon icon={SidebarSimpleIcon} size={15} state={sessionsShown ? "on" : "rest"} /></button>{/snippet}</Tip>
      {#if chat}<OpenInAgent {chat} {local} {onnotice} />{/if}
    {/if}
  </div>
  {#if phone}
    <div class="ch-two">
      <button class="btn" type="button" onclick={copyLink}><Icon icon={LinkSimpleHorizontalIcon} size={15} />Copy link</button>
      {#if chat}<OpenInAgent {chat} {local} {onnotice} />{/if}
    </div>
  {/if}
  <div class="ch-view"><ChatViewSwitch {id} {node} {message} view={memoryView ? "memory" : "chat"} /></div>
</header>

<style>
  .chat-h {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 20px 32px 18px;
    border-bottom: var(--border-divider);
  }
  .ch-view { display: flex; }
  .ch-top {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px 16px;
  }
  .ch-title {
    flex: 1 1 320px;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .ch-title .h1 {
    font: var(--type-title);
  }
  .ch-title :global(.mark) {
    flex: none;
    width: 24px;
    height: 24px;
  }
  .chat-m {
    min-height: 0;
    gap: 4px 12px;
    font: var(--type-list-sm);
    color: var(--text-faint);
  }
  .ch-a {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--text-faint);
  }
  .ch-a:hover {
    color: var(--text-strong);
  }
  .ch-age::before {
    content: "· ";
    margin-left: -8px;
  }
  :global(.chat-overflow) { display: grid; place-items: center; width: 32px; height: 32px; border-radius: var(--radius-control); color: var(--text-muted); }
  :global(.chat-overflow:hover) { background: var(--bg-selected); }
  .overflow-glyph { width: 20px; height: 20px; background: currentColor; mask: url("../assets/ragabond/icons/dots-three.svg") center / contain no-repeat; }
  /* Two buttons side by side across the width; one alone takes all of it. */
  .ch-two {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(0, 1fr));
    gap: 8px;
  }
  .ch-two > :global(.btn) {
    justify-content: center;
    min-height: 42px;
    border-radius: var(--radius-pill);
  }
  .ch-two > :global(.btn:last-child:not(:first-child)) {
    background: var(--bg-selected);
    color: var(--text-body);
    border-color: transparent;
  }
  @media (max-width: 700px) {
    .chat-h {
      padding: 14px 16px;
    }
  }
</style>
