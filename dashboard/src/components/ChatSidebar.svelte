<script lang="ts">
// Beside a chat: the other chats from the same project, as a list to move
// between, then the places it moved on, the notes a model wrote of it when
// the person had it annotated, the pull requests, issues, commits
// and files it touched, the memories its agent recalled, an
// outline of the reader's own prompts and the memories saved
// from this chat. On a phone it takes the place of the transcript while open,
// so it offers a way back. The subagents a chat started are listed beside
// the transcript instead (see TranscriptView).

import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import BrainIcon from "phosphor-svelte/lib/BrainIcon";
import ChatIcon from "phosphor-svelte/lib/ChatIcon";
import FolderIcon from "phosphor-svelte/lib/FolderIcon";
import ListNumbersIcon from "phosphor-svelte/lib/ListNumbersIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import {
  type Correction,
  chatAnnotation,
  correct,
  type Notes,
  Refused,
  runStatus,
} from "../lib/annotations";
import { assistantOptions } from "../lib/assistant";
import { whenLabel } from "../lib/browse";
import { chapterAt, chatChapters, type Summarizing, summarize } from "../lib/chapters";
import { homeTimeZoneOptions } from "../lib/homeTimeZone";
import { concerns, onChange } from "../lib/live";
import { plainTitle } from "../lib/markdown";
import { saidText } from "../lib/message";
import { stableRead } from "../lib/queries";
import { label, type NativeRecord, recalledIn } from "../lib/records";
import { chatReferences, touched } from "../lib/references";
import { chatHref, projectHref, recordHref, recordsHref } from "../lib/route.svelte";
import { settingsOptions } from "../lib/settings";
import { recency } from "../lib/tone";
import type { ChatSummary, Message } from "../lib/types";
import AnnotateControl from "./AnnotateControl.svelte";
import ChatAnnotation from "./ChatAnnotation.svelte";
import ChatChapters from "./ChatChapters.svelte";
import ChatPlace from "./ChatPlace.svelte";
import ChatRecalled from "./ChatRecalled.svelte";
import ChatReferences from "./ChatReferences.svelte";
import KindIcon from "./KindIcon.svelte";
import LeaveOutChat from "./LeaveOutChat.svelte";
import SubagentPill from "./SubagentPill.svelte";

let {
  id,
  machine,
  chat,
  sessions,
  prompts,
  currentMessage,
  currentOrdinal,
  records,
  recordsError,
  memoryParams,
  closable,
  onclose,
  onprompt,
}: {
  id: string;
  /** The machine the chat shown is read from. */
  machine: string;
  chat: ChatSummary | undefined;
  sessions: readonly ChatSummary[];
  /** What a person said in the loaded part of the chat, in order. */
  prompts: readonly Message[];
  currentMessage: string;
  /** Where in the chat the reader is, as a message ordinal. */
  currentOrdinal: number | undefined;
  records: readonly NativeRecord[] | undefined;
  recordsError: Error | null;
  memoryParams: URLSearchParams;
  /** Whether the list covers the transcript, as on a phone, and so offers a way back. */
  closable: boolean;
  onclose: () => void;
  onprompt: (message: string) => void;
} = $props();
const now = Date.now();
// The places the chat moved on; most chats have none. They are found again
// when the chat changes.
const chapters = createQuery(() => ({
  ...stableRead,
  // Read once the catalogue names the machine the chat is on.
  enabled: chat !== undefined,
  queryKey: ["chapters", id, chat?.machine],
  queryFn: ({ signal }) => chatChapters(id, chat?.machine ?? machine, signal),
}));
// The memories its agent asked for or was given at its start, from the
// usage log; most chats have none, and none shows nothing.
const recalled = createQuery(() => ({
  ...stableRead,
  enabled: chat !== undefined,
  queryKey: ["recalled", id, chat?.machine],
  queryFn: ({ signal }) => recalledIn(id, chat?.machine ?? machine, signal),
}));
// The pull requests, issues, commits and files it touched; none, or a
// service too old to say, shows nothing.
const references = createQuery(() => ({
  ...stableRead,
  enabled: chat !== undefined,
  queryKey: ["references", id, chat?.machine],
  queryFn: ({ signal }) => chatReferences(id, chat?.machine ?? machine, signal),
}));
const referenced = $derived(touched(references.data?.references ?? []));
// The notes a model wrote of it, if the person had it annotated; and whether
// the service annotates for this group, so the way to do it is offered.
const annotation = createQuery(() => ({
  ...stableRead,
  enabled: chat !== undefined,
  queryKey: ["annotation", id, chat?.machine],
  queryFn: ({ signal }) => chatAnnotation(id, chat?.machine ?? machine, signal),
}));
const annotating = createQuery(() => ({
  queryKey: ["annotations", "run"],
  queryFn: ({ signal }) => runStatus(signal),
}));
// The person corrects the notes where this dashboard takes their decisions,
// as it takes their settings: the machine itself, or with a services
// configuration.
const settings = createQuery(() => settingsOptions);
let correcting = $state(false);
let correctionFailure = $state("");
// A failure belongs to the chat it was about.
$effect(() => {
  void id;
  correctionFailure = "";
});
async function oncorrect(correction: Correction): Promise<void> {
  const shown = annotation.data?.annotation;
  if (!shown || correcting) return;
  const key = ["annotation", id, chat?.machine];
  correcting = true;
  correctionFailure = "";
  try {
    const now = await correct({ id, node: chat?.machine ?? machine }, shown.revision, correction);
    queries.setQueryData(key, (old: Notes | undefined) =>
      old ? { ...old, annotation: now ?? undefined } : old,
    );
  } catch (error) {
    correctionFailure = error instanceof Error ? error.message : String(error);
    if (error instanceof Refused && error.stale) void annotation.refetch();
  } finally {
    correcting = false;
  }
}
const timeZone = createQuery(() => homeTimeZoneOptions);
// Summarize is offered where Mashy is set up or the service annotates for
// the group (it then writes the chat's notes too); it runs when pressed.
const assistant = createQuery(() => assistantOptions);
const queries = useQueryClient();
let pressed = $state<{ chat: string; state: Summarizing } | undefined>();
const summarizing = $derived<Summarizing | undefined>(
  assistant.data?.enabled || annotating.data?.enabled
    ? pressed?.chat === `${machine}/${id}`
      ? pressed.state
      : { state: "idle" }
    : undefined,
);
async function onsummarize() {
  const key = `${machine}/${id}`;
  const query = ["chapters", id, chat?.machine];
  pressed = { chat: key, state: { state: "busy" } };
  try {
    queries.setQueryData(query, await summarize(id, chat?.machine ?? machine));
    pressed = { chat: key, state: { state: "idle" } };
    // The service may have written the chat's notes with its summary.
    void annotation.refetch();
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    pressed = { chat: key, state: { state: "failed", message } };
  }
}
$effect(() => {
  const [chatId, from] = [id, machine];
  return onChange((change) => {
    if (!concerns(change, chatId, from)) return;
    void chapters.refetch();
    void recalled.refetch();
    void references.refetch();
    void annotation.refetch();
  });
});
// How many chats the project holds, for the list's heading.
const projectCount = $derived(
  chat ? sessions.filter((session) => session.projectKey === chat.projectKey).length : 0,
);
// Other chats from the same project, with this one kept in view.
const projectSessions = $derived.by(() => {
  if (!chat) return [];
  const same = sessions.filter((session) => session.projectKey === chat.projectKey).slice(0, 6);
  // Compared by identity, not by object: the catalogue's two lists are copied apart.
  const listed = same.some((session) => session.id === chat.id && session.machine === chat.machine);
  return listed ? same : [chat, ...same.slice(0, 5)];
});
</script>

<nav class="sess" aria-label="Prompts and sessions">
  {#if closable}<button class="btn sessclose" type="button" onclick={onclose}><Icon icon={XIcon} size={15} />Back to chat</button>{/if}
  {#if chat?.projectKey}
    <h2 class="cs-h"><a href={projectHref(chat.projectKey)}><Icon icon={FolderIcon} size={14} /><span>{chat.projectName}</span></a><span class="cs-n" title="{projectCount.toLocaleString()} chat{projectCount === 1 ? '' : 's'}"><Icon icon={ChatIcon} size={12} />{projectCount.toLocaleString()}<span class="vh">{projectCount === 1 ? " chat" : " chats"}</span></span></h2>
  {/if}
  {#if projectSessions.length}
    <div class="cs-l">
      {#each projectSessions as session (session.machine + session.id)}
        {@const current = session.id === id && session.machine === machine}
        <a class="cs-r" class:on={current} href={chatHref(session.id, session.machine)} aria-current={current ? "page" : undefined}>
          <span class="cs-t"><b>{plainTitle(session.title)}</b><small class={recency(session.updatedMs, now)}>{whenLabel(session.updatedMs, now)}</small></span>
          <span class="cs-m"><ChatPlace agent={session.agent} machine={session.machine} /><SubagentPill chat={session} /></span>
        </a>
      {/each}
    </div>
  {/if}
  {#if chapters.data?.chapters.length}
    <ChatChapters chapters={chapters.data} current={chapterAt(chapters.data.chapters, currentOrdinal)} timeZone={timeZone.data} {summarizing} {onsummarize} onchapter={onprompt} />
  {/if}
  <ChatAnnotation annotation={annotation.data?.annotation} topics={annotation.data?.topics} subjects={annotation.data?.subjects} messageHref={(message) => chatHref(id, machine, message)} action={annotating.data?.enabled && chat ? annotate : undefined} oncorrect={settings.data?.editable ? (correction) => void oncorrect(correction) : undefined} {correcting} failure={correctionFailure} />
  {#if settings.data?.editable && chat}<LeaveOutChat {id} node={chat.machine ?? machine} />{/if}
  {#snippet annotate()}<AnnotateControl compact target={{ chats: [{ id, node: chat?.machine ?? machine }] }} />{/snippet}
  <ChatReferences items={referenced} truncated={references.data?.truncated ?? false} messageHref={(message) => chatHref(id, machine, message)} />
  <ChatRecalled records={recalled.data?.records ?? []} started={chat?.createdMs} back={chatHref(id, machine)} />
  {#if prompts.length >= 2}
    <div class="outl">
      <h2 class="cs-h"><span><Icon icon={ListNumbersIcon} size={14} />Your prompts</span></h2>
      <div class="outl-l">
        {#each prompts as message, index (message.id)}
          <button type="button" class:on={currentMessage === message.id} aria-current={currentMessage === message.id ? "location" : undefined} onclick={() => onprompt(message.id)}><small>{index + 1}</small><span>{saidText(message).replace(/\s+/g, " ").slice(0, 80)}</span></button>
        {/each}
      </div>
    </div>
  {/if}
  <h2 class="cs-h"><a href={recordsHref(memoryParams)}><Icon icon={BrainIcon} size={14} /><span>Memory from this chat</span></a></h2>
  {#if recordsError}<p class="meta" role="alert">{recordsError.message}</p>{/if}
  {#each records ?? [] as record (record.id)}
    {@const revision = record.revisions.find((revision) => revision.revision === record.currentRevision)}
    {#if revision}<a class="cs-mem" href={recordHref(record.id, record.node, recordsHref(memoryParams))}><b class="clamp">{revision.statement}</b><small><KindIcon kind={revision.details.kind} size={12} />{label(revision.details.state).toLowerCase()}</small></a>{/if}
  {/each}
  {#if records && !records.length}<p class="cs-none">Nothing saved from this chat.</p>{/if}
</nav>

<style>
  .sess {
    gap: 6px;
    padding: 12px;
  }
  .cs-h {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 32px;
    padding: 6px 8px 4px;
    font-size: 13.5px;
    font-weight: var(--weight-strong);
    color: var(--text-strong);
  }
  .cs-h:not(.sess > :first-child) {
    margin-top: 14px;
    font-size: 12px;
    font-weight: var(--weight-label);
    color: var(--text-faint);
  }
  .cs-h > a,
  .cs-h > span:first-child {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
    color: inherit;
  }
  .cs-h > a > span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sess > .cs-h:first-child > a :global(svg) {
    display: none;
  }
  /* The project's name heads the column in a band of its own. */
  .sess > .cs-h:first-child {
    min-height: 46px;
    margin: -12px -12px 6px;
    padding: 0 20px;
    border-bottom: var(--border-divider);
  }
  .sess:has(> .sessclose) > .cs-h:nth-child(2) {
    min-height: 46px;
    margin: 0 -12px 6px;
    padding: 0 20px;
    border-bottom: var(--border-divider);
  }
  .cs-n {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 12px;
    font-weight: var(--weight-regular);
    color: var(--text-faint);
  }
  .cs-l {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .cs-r {
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 10px;
    border-radius: var(--radius-6);
    color: var(--text-strong);
  }
  .cs-r:hover {
    background: var(--surface-hover);
    color: var(--text-strong);
  }
  .cs-r.on {
    background: var(--selected-surface);
  }
  .cs-t {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }
  .cs-t b {
    flex: 1;
    min-width: 0;
    font-size: 13px;
    font-weight: var(--weight-strong);
    line-height: 1.4;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
  }
  .cs-t small {
    flex: none;
    font-size: 12px;
    color: var(--text-faint);
  }
  .cs-m {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--text-faint);
  }
  .cs-m :global(.mark) {
    width: 16px;
    height: 16px;
  }
  /* In the narrow list a subagent's pill takes a line of its own, whole. */
  .cs-m :global(.pill.fork) {
    max-width: 100%;
  }
  .cs-mem {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0 2px;
    padding: 10px 12px;
    border-radius: var(--radius-7);
    background: var(--surface-raised);
    box-shadow:
      0 0 0 var(--stroke-outline) var(--memory-ring),
      var(--memory-glow);
    font-size: 12.5px;
    line-height: 1.45;
    color: var(--text-strong);
  }
  .cs-mem small {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11.5px;
    color: var(--text-faint);
  }
  .vh {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .cs-none {
    padding: 0 8px;
    font-size: 12.5px;
    color: var(--text-faint);
  }
</style>
