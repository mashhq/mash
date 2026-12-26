<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import ArrowClockwiseIcon from "phosphor-svelte/lib/ArrowClockwiseIcon";
import ArrowElbowDownRightIcon from "phosphor-svelte/lib/ArrowElbowDownRightIcon";
import ArrowUpIcon from "phosphor-svelte/lib/ArrowUpIcon";
import StopIcon from "phosphor-svelte/lib/StopIcon";
import TrashIcon from "phosphor-svelte/lib/TrashIcon";
import { tick } from "svelte";
import { MediaQuery } from "svelte/reactivity";
import Icon from "$lib/components/Icon.svelte";
import { agentInfo, agents, paintMark } from "../lib/agents";
import { asset } from "../lib/asset";
import { answer, assistantOptions, linkify, type OpenChat, PASSAGE } from "../lib/assistant";
import { chipIcon as icon } from "../lib/chipIcon";
import { plainTitle } from "../lib/markdown";
import { clipPassage, mashy, PASSAGE_QUESTIONS } from "../lib/mashy.svelte";
import { catalogOptions } from "../lib/queries";
import { router } from "../lib/route.svelte";
import MashyPassage from "./MashyPassage.svelte";
import MashyProgress from "./MashyProgress.svelte";
import MashyUnset from "./MashyUnset.svelte";
import MessageBody from "./MessageBody.svelte";

// Bondito is always shown, so people know it exists. Without a model to ask,
// it says so up front, with where to set one up, rather than offering
// questions it cannot answer.
const status = createQuery(() => assistantOptions);
const unset = $derived(status.data?.enabled === false);
const catalogue = createQuery(() => catalogOptions);
const route = $derived(router.current);
// On a chat's page, "this chat" means the one on screen.
const openChat = $derived.by((): OpenChat | undefined => {
  if (route.page !== "chat") return undefined;
  const machine = route.node || catalogue.data?.localNode || "";
  const title = catalogue.data?.all.find(
    (chat) => chat.id === route.id && chat.machine === machine,
  )?.title;
  return {
    id: route.id,
    ...(route.node ? { node: route.node } : {}),
    ...(title ? { title: plainTitle(title) } : {}),
  };
});
const questionChat = $derived(mashy.contextFor(openChat));
const suggestions = $derived(
  mashy.passage
    ? PASSAGE_QUESTIONS
    : openChat
      ? ["Summarise this chat", "What was decided here?", "What was left unfinished?"]
      : [
          "What did I work on yesterday?",
          "What have I decided recently?",
          "Which chats were about the dashboard?",
        ],
);
let draft = $state("");
let log = $state<HTMLElement>();
let input = $state<HTMLTextAreaElement>();
// Whether the reader is at the newest words. Scrolled up to read, they stay there.
let following = $state(true);
let bandVisible = $state(false);
const empty = $derived(!mashy.turns.length && !mashy.busy && !mashy.note);

// Keep the newest words in view while they arrive, for a reader who is there.
$effect(() => {
  void mashy.answer;
  void mashy.turns.length;
  void mashy.phase;
  void mashy.note;
  if (log && following && !empty) log.scrollTop = log.scrollHeight;
});
function scrolled(): void {
  if (log) following = log.scrollHeight - log.scrollTop - log.clientHeight < 48;
}
// The box grows with what is typed, up to a few lines.
function resize(): void {
  if (!input) return;
  input.style.height = "auto";
  input.style.height = `${Math.min(input.scrollHeight + 2, 132)}px`;
}
const SHEET = "(max-width: 700px), (max-height: 500px)";
// On a phone the chat covers the page, so the Back button belongs to it:
// Back closes the sheet, and Back from a chat it linked to returns to it.
function sheetEntry(): boolean {
  return (history.state as { mashy?: boolean } | null)?.mashy === true;
}
async function show(): Promise<void> {
  mashy.toggle(true);
  following = true;
  await tick();
  input?.focus();
}
async function hide(): Promise<void> {
  mashy.toggle(false);
  await tick();
  document.getElementById("bondito-toggle")?.focus();
}
async function close(): Promise<void> {
  // Leaving the sheet's own history entry closes it, in `popstate` below.
  if (sheetEntry()) history.back();
  else await hide();
}
// Safari's attribute for a multi-line field, which the element's types omit.
const uncorrected: Record<string, string> = { autocorrect: "off" };
const reducedMotion = new MediaQuery("(prefers-reduced-motion: reduce)");
$effect(() => {
  const reduce = reducedMotion.current;
  if (mashy.open) {
    bandVisible = true;
    following = true;
    void tick().then(() => {
      if (!mashy.open) return;
      resize();
      input?.focus();
    });
  } else if (reduce) {
    bandVisible = false;
  }
});
function settleBand(event: AnimationEvent): void {
  if (event.target === event.currentTarget && event.animationName === "bondito-exit" && !mashy.open)
    bandVisible = false;
}
async function submit(text: string): Promise<void> {
  if (!text.trim() || mashy.busy) return;
  draft = "";
  following = true;
  if (status.data?.enabled) void mashy.ask(text, openChat);
  else mashy.unavailable(text);
  await tick();
  resize();
  input?.focus();
}
// A link to a chat or a memory is shown as a chip: the agent's mark and a
// short name. The marks are drawn here, from the chat list, never from what
// the model wrote.
function chips(node: HTMLElement): { destroy(): void } {
  const draw = (): void => {
    dress(node);
    for (const link of node.querySelectorAll<HTMLAnchorElement>(
      "a[href^='#/chat/'], a[href^='#/record/']",
    )) {
      if (link.dataset.chip) continue;
      link.dataset.chip = "1";
      link.classList.add("mashy-chip");
      const href = link.getAttribute("href") ?? "";
      if (!href.startsWith("#/chat/")) {
        link.classList.add("mem");
        continue;
      }
      const id = decodeURIComponent(href.slice(7).split("?", 1)[0] ?? "");
      const chat = catalogue.data?.all.find((entry) => entry.id === id);
      if (!chat) continue;
      const mark = document.createElement("span");
      paintMark(mark, agentInfo(chat.agent));
      link.prepend(mark);
      link.title = `${plainTitle(chat.title)} · ${agentInfo(chat.agent).name}`;
    }
  };
  draw();
  const observer = new MutationObserver(draw);
  observer.observe(node, { childList: true, subtree: true });
  return { destroy: () => observer.disconnect() };
}
// The rest of what an answer may hold beyond chats and memories: places to
// go (a project, an agent, a machine, the full search), quoted words, and
// commands to copy. All of it is drawn from the link or text itself.
function dress(node: HTMLElement): void {
  for (const link of node.querySelectorAll<HTMLAnchorElement>(
    "a[href^='#/project'], a[href^='#/agent/'], a[href^='#/machine/'], a[href^='#/search']",
  )) {
    if (link.dataset.chip) continue;
    link.dataset.chip = "1";
    const href = link.getAttribute("href") ?? "";
    if (href.startsWith("#/search")) {
      link.classList.add("mashy-all");
      link.prepend(icon("search"));
      link.append(icon("next"));
      continue;
    }
    link.classList.add("mashy-chip", "place");
    if (href.startsWith("#/agent/")) {
      const agent = decodeURIComponent(href.slice(8).split("?", 1)[0] ?? "");
      if (agent in agents) {
        const known = agentInfo(agent as keyof typeof agents);
        const mark = document.createElement("span");
        paintMark(mark, known);
        link.prepend(mark);
      }
    } else link.prepend(icon(href.startsWith("#/project") ? "project" : "machine"));
  }
  // A guide opens on the documentation site, beside the dashboard.
  for (const link of node.querySelectorAll<HTMLAnchorElement>(
    "a[href^='https://ragabond.ai/'], a[href^='https://getmash.io/']",
  )) {
    if (link.dataset.chip) continue;
    link.dataset.chip = "1";
    link.classList.add("mashy-chip", "place");
    link.target = "_blank";
    link.rel = "noopener";
    link.prepend(icon("guide"));
  }
  // A quote and who said it belong in one card, also when the model left a
  // blank line between them and they arrived as two.
  for (const said of node.querySelectorAll<HTMLElement>("blockquote")) {
    const before = said.previousElementSibling;
    if (!(before instanceof HTMLElement) || before.tagName !== "BLOCKQUOTE") continue;
    if (!/^\s*—/.test(said.textContent ?? "") || /—\s*\S/.test(before.textContent ?? "")) continue;
    before.append(...said.childNodes);
    delete before.dataset.chip;
    before.classList.remove("own");
    said.remove();
  }
  // A quote is a card; the reader's own words are marked apart from an agent's.
  for (const quote of node.querySelectorAll<HTMLElement>("blockquote")) {
    if (quote.dataset.chip) continue;
    quote.dataset.chip = "1";
    quote.classList.add("mashy-quote");
    if (/—\s*You\b/.test(quote.textContent ?? "")) quote.classList.add("own");
  }
  // A Ragabond command in the text can be copied.
  for (const code of node.querySelectorAll<HTMLElement>("code")) {
    if (code.dataset.chip || code.closest("pre") || !/^mash\s/.test(code.textContent ?? ""))
      continue;
    code.dataset.chip = "1";
    const copy = document.createElement("button");
    copy.type = "button";
    copy.className = "mashy-copy";
    copy.textContent = "Copy";
    copy.addEventListener("click", () => {
      void navigator.clipboard.writeText(code.textContent ?? "").then(() => {
        copy.textContent = "Copied";
        setTimeout(() => {
          copy.textContent = "Copy";
        }, 2000);
      });
    });
    code.after(copy);
  }
}
// Selecting text in a transcript offers to ask Bondito about it.
let picked = $state<{ text: string; left: number; top: number } | null>(null);
function selected(): void {
  const selection = document.getSelection();
  const text = selection?.toString().trim() ?? "";
  const anchor = selection?.anchorNode?.parentElement;
  if (!selection || selection.isCollapsed || text.length < 3 || !anchor?.closest(".chat .hitbox")) {
    picked = null;
    return;
  }
  const box = selection.getRangeAt(0).getBoundingClientRect();
  picked = {
    text: text.slice(0, PASSAGE),
    left: Math.max(8, Math.min(box.left, window.innerWidth - 150)),
    top: Math.min(box.bottom + 8, window.innerHeight - 52),
  };
}
async function askAbout(): Promise<void> {
  if (!picked) return;
  mashy.about(picked.text, openChat);
  picked = null;
  document.getSelection()?.removeAllRanges();
  following = true;
  await tick();
  input?.focus();
}
// A link in an answer opens in the dashboard behind; on a phone the sheet
// covers it, so it steps aside.
function followed(event: MouseEvent): void {
  if (!(event.target instanceof Element) || !event.target.closest("a[href^='#/']")) return;
  // The sheet's history entry stays behind the page the link opens.
  if (window.matchMedia(SHEET).matches) mashy.toggle(false);
}
</script>

<svelte:document onselectionchange={selected} />
<svelte:window
  onpopstate={() => {
    if (sheetEntry() && window.matchMedia(SHEET).matches) void show();
    else if (mashy.open && window.matchMedia(SHEET).matches) void hide();
  }}
  onkeydown={(event) => {
    // Escape closes Bondito when nothing else took it, such as an open find bar.
    if (event.key !== "Escape" || !mashy.open || event.defaultPrevented) return;
    const focused = document.activeElement;
    if (!focused || focused === document.body || focused.closest("#mashy, #bondito-toggle")) void close();
  }}
/>
{#if bandVisible}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
  <section id="mashy" aria-label="Bondito" inert={!mashy.open} class:closing={!mashy.open} onclick={followed}>
    <header onanimationend={settleBand}>
      <h2>Bondito</h2>
      {#if mashy.turns.length}<button type="button" aria-label="Start over" title="Start over" onclick={() => { mashy.clear(); input?.focus(); }}><Icon icon={TrashIcon} size={16} /></button>{/if}
      <button type="button" aria-label="Close Bondito" title="Close" onclick={() => void close()}><span class="close-glyph" aria-hidden="true"></span></button>
    </header>
    <div class="mashy-log" bind:this={log} onscroll={scrolled} aria-live="polite" aria-busy={mashy.busy}>
      {#if questionChat}<span class="mashy-ctx"><i></i>About: {questionChat.title ?? `chat ${questionChat.id.slice(-8)}`}</span>{/if}
      {#if empty && unset}
        <MashyUnset leave={() => void close()} />
      {:else if empty}
        <div class="mashy-hello">
          <img src={asset("mashy.png")} alt="" />
          <p>Hi, I’m Bondito. Ask me about anything in your past chats{openChat ? ", or about the chat you have open" : ""}.</p>
          {#if !mashy.pendingPassage}<div class="mashy-sugg">
            {#each suggestions as suggestion (suggestion)}<button type="button" onclick={() => void submit(suggestion)}>{suggestion}</button>{/each}
          </div>{/if}
        </div>
      {/if}
      {#each mashy.turns as turn, index (index)}
        {#if turn.role === "user"}
          <!-- A question shows its passage when it is the first about it. -->
          {#if turn.passage && turn.passage !== mashy.turns.findLast((earlier, at) => at < index && earlier.role === "user")?.passage}
            <blockquote class="mashy-quoted">“{clipPassage(turn.passage)}”</blockquote>
          {/if}
          <div class="mashy-q">{turn.content}</div>
        {:else}
          {@const said = answer(turn.content)}
          <div class="mashy-a" use:chips><MessageBody inApp text={linkify(said.body)} /></div>
          <!-- An answer that offers nothing to ask next, a greeting say, is
               followed by the questions the chat started with. -->
          {@const next = said.next.length ? said.next : suggestions}
          {#if index === mashy.turns.length - 1 && !mashy.busy && !mashy.note && !mashy.pendingPassage}
            <div class="mashy-sugg next">
              {#each next as question (question)}<button type="button" onclick={() => void submit(question)}><Icon icon={ArrowElbowDownRightIcon} size={13} />{question}</button>{/each}
            </div>
          {/if}
        {/if}
      {/each}
      {#if mashy.answer}<div class="mashy-a" use:chips><MessageBody inApp text={linkify(answer(mashy.answer).body)} /></div>{/if}
      {#if mashy.phase === "searching"}
        <MashyProgress />
      {/if}
      {#if mashy.note}
        <div class="mashy-note" class:bad={mashy.note.kind === "error"} role={mashy.note.kind === "error" ? "alert" : "status"}>
          <strong>{mashy.note.title}</strong>
          {#if mashy.note.text}<span>{mashy.note.text}</span>{/if}
          {#if mashy.note.link}<a class="btn" href={mashy.note.link.href} onclick={() => void close()}>{mashy.note.link.label}</a>{/if}
          {#if mashy.note.retry}<button class="btn" type="button" onclick={() => mashy.retry()}><Icon icon={ArrowClockwiseIcon} size={14} />{mashy.note.kind === "stopped" ? "Ask again" : "Retry"}</button>{/if}
        </div>
      {/if}
      <MashyPassage ask={(question) => void submit(question)} />
    </div>
    <form onsubmit={(event) => { event.preventDefault(); void submit(draft); }}>
      <label class="sr-only" for="mashy-question">Ask Bondito about your past chats</label>
      <textarea
        id="mashy-question"
        rows="1"
        enterkeyhint="send"
        autocomplete="off"
        spellcheck="false"
        {...uncorrected}
        disabled={unset}
        placeholder={mashy.busy ? "Bondito is answering…" : "Ask Bondito"}
        bind:this={input}
        bind:value={draft}
        oninput={resize}
        onkeydown={(event) => {
          if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
            event.preventDefault();
            void submit(draft);
          }
        }}
      ></textarea>
      {#if mashy.busy}
        <button class="go" type="button" aria-label="Stop" title="Stop" onclick={() => mashy.stop()}><Icon icon={StopIcon} size={15} /></button>
      {:else}
        <button class="go" type="submit" aria-label="Send" title="Send" disabled={!draft.trim()}><Icon icon={ArrowUpIcon} size={17} /></button>
      {/if}
    </form>
  </section>
{/if}
{#if picked}
  <button id="mashy-pick" type="button" style:left="{picked.left}px" style:top="{picked.top}px" onpointerdown={(event) => event.preventDefault()} onclick={() => void askAbout()}>
    <img src={asset("mashy.png")} alt="" />Ask Bondito
  </button>
{/if}
<style>
  .close-glyph { width: 20px; height: 20px; background: currentColor; mask: url("../assets/ragabond/icons/sparkle.svg") center / contain no-repeat; }
</style>
