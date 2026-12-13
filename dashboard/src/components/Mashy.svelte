<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import ArrowClockwiseIcon from "phosphor-svelte/lib/ArrowClockwiseIcon";
import ArrowElbowDownRightIcon from "phosphor-svelte/lib/ArrowElbowDownRightIcon";
import ArrowUpIcon from "phosphor-svelte/lib/ArrowUpIcon";
import StopIcon from "phosphor-svelte/lib/StopIcon";
import TrashIcon from "phosphor-svelte/lib/TrashIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import { tick } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import { agentInfo, agents, paintMark } from "../lib/agents";
import { asset } from "../lib/asset";
import { answer, assistantOptions, linkify, type OpenChat, PASSAGE } from "../lib/assistant";
import { chipIcon as icon } from "../lib/chipIcon";
import { plainTitle } from "../lib/markdown";
import { clipPassage, mashy, PASSAGE_QUESTIONS } from "../lib/mashy.svelte";
import { catalogOptions } from "../lib/queries";
import { router } from "../lib/route.svelte";
import { WAITING_INTERVAL, waitingPhrase } from "../lib/waiting";
import MashyButton from "./MashyButton.svelte";
import MashyPassage from "./MashyPassage.svelte";
import MashyUnset from "./MashyUnset.svelte";
import MessageBody from "./MessageBody.svelte";

// Mashy is always shown, so people know it exists. Without a model to ask,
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
// While Mashy looks things up, what it says changes every few seconds.
let waited = $state(0);
$effect(() => {
  if (mashy.phase !== "searching") return;
  waited = 0;
  const timer = setInterval(() => {
    waited += 1;
  }, WAITING_INTERVAL);
  return () => clearInterval(timer);
});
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
  // Back to the circle in the corner (MashyButton.svelte).
  document.getElementById("mashy-fab")?.focus();
}
async function open(): Promise<void> {
  if (window.matchMedia(SHEET).matches && !sheetEntry()) history.pushState({ mashy: true }, "");
  await show();
}
async function close(): Promise<void> {
  // Leaving the sheet's own history entry closes it, in `popstate` below.
  if (sheetEntry()) history.back();
  else await hide();
}
// The window can be moved by its header, away from what it covers. Where it
// was left is remembered for this browser; a double click puts it back.
const PLACE = "mashy.place";
// Safari's attribute for a multi-line field, which the element's types omit.
const uncorrected: Record<string, string> = { autocorrect: "off" };
let panel = $state<HTMLElement>();
// A phone's keyboard shrinks what is visible without resizing the page, and
// the browser scrolls a fixed sheet's top out of sight to show the field.
// The sheet follows the visible part of the screen instead, so its top bar
// stays at the top and the question box sits on the keyboard.
$effect(() => {
  const sheet = panel;
  const seen = window.visualViewport;
  if (!sheet || !seen) return;
  const follow = (): void => {
    sheet.style.setProperty("--seen-top", `${seen.offsetTop}px`);
    sheet.style.setProperty("--seen-height", `${seen.height}px`);
  };
  follow();
  seen.addEventListener("resize", follow);
  seen.addEventListener("scroll", follow);
  return () => {
    seen.removeEventListener("resize", follow);
    seen.removeEventListener("scroll", follow);
  };
});
let moved = $state(placed());
let grip: { x: number; y: number; left: number; top: number } | undefined;
function placed(): { x: number; y: number } {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(PLACE) ?? "null");
    if (saved && typeof saved === "object" && "x" in saved && "y" in saved) {
      const { x, y } = saved;
      if (typeof x === "number" && typeof y === "number") return { x, y };
    }
  } catch {
    // Without storage the window starts in its corner.
  }
  return { x: 0, y: 0 };
}
function place(x: number, y: number): void {
  moved = { x, y };
  try {
    localStorage.setItem(PLACE, JSON.stringify(moved));
  } catch {
    // Not remembered, and nothing else depends on it.
  }
}
// Keep the whole window on screen, whatever the offset or the window's size.
function keepIn(): void {
  if (!panel || window.matchMedia(SHEET).matches) return;
  const box = panel.getBoundingClientRect();
  const x = moved.x + Math.min(Math.max(8 - box.left, 0), window.innerWidth - 8 - box.right);
  const y = moved.y + Math.min(Math.max(8 - box.top, 0), window.innerHeight - 8 - box.bottom);
  if (x !== moved.x || y !== moved.y) moved = { x, y };
}
$effect(() => {
  if (panel) keepIn();
});
function grab(event: PointerEvent): void {
  if (event.button !== 0 || window.matchMedia(SHEET).matches) return;
  if (!(event.target instanceof Element) || event.target.closest("button")) return;
  if (!(event.currentTarget instanceof HTMLElement) || !panel) return;
  const box = panel.getBoundingClientRect();
  grip = {
    x: event.clientX - moved.x,
    y: event.clientY - moved.y,
    left: box.left - moved.x,
    top: box.top - moved.y,
  };
  event.currentTarget.setPointerCapture(event.pointerId);
  event.preventDefault();
}
function drag(event: PointerEvent): void {
  if (!grip || !panel) return;
  const low = (edge: number, span: number, limit: number, wanted: number): number =>
    Math.min(Math.max(wanted, 8 - edge), Math.max(8 - edge, limit - 8 - span - edge));
  place(
    low(grip.left, panel.offsetWidth, window.innerWidth, event.clientX - grip.x),
    low(grip.top, panel.offsetHeight, window.innerHeight, event.clientY - grip.y),
  );
}
function drop(): void {
  grip = undefined;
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
  for (const link of node.querySelectorAll<HTMLAnchorElement>("a[href^='https://getmash.io/']")) {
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
  // A Mash command in the text can be copied.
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
// Selecting text in a transcript offers to ask Mashy about it.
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
  mashy.about(picked.text);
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
  onresize={keepIn}
  onpopstate={() => {
    if (sheetEntry() && window.matchMedia(SHEET).matches) void show();
    else if (mashy.open && window.matchMedia(SHEET).matches) void hide();
  }}
  onkeydown={(event) => {
    // Escape closes Mashy when nothing else took it, such as an open find bar.
    if (event.key !== "Escape" || !mashy.open || event.defaultPrevented) return;
    const focused = document.activeElement;
    if (!focused || focused === document.body || focused.closest("#mashy, #mashy-fab")) void close();
  }}
/>
{#if mashy.open}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
  <section id="mashy" class:fresh={empty} aria-label="Mashy" bind:this={panel} style:translate="{moved.x}px {moved.y}px" onclick={followed}>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <header title="Drag to move" onpointerdown={grab} onpointermove={drag} onpointerup={drop} onpointercancel={drop} ondblclick={(event) => { if (!(event.target instanceof Element) || !event.target.closest("button")) place(0, 0); }}>
      {#if !(empty && unset)}<img src={asset("mashy.png")} alt="" />{/if}<!-- Unset, Mashy stands in the panel, so the header only names it. -->
      <div><strong>Mashy</strong></div>
      {#if mashy.turns.length}<button type="button" aria-label="Start over" title="Start over" onclick={() => { mashy.clear(); input?.focus(); }}><Icon icon={TrashIcon} size={16} /></button>{/if}
      <button type="button" aria-label="Close Mashy" title="Close" onclick={() => void close()}><Icon icon={XIcon} size={18} /></button>
    </header>
    <div class="mashy-log" bind:this={log} onscroll={scrolled} aria-live="polite" aria-busy={mashy.busy}>
      {#if openChat}<span class="mashy-ctx"><i></i>About: {openChat.title ?? `chat ${openChat.id.slice(-8)}`}</span>{/if}
      {#if empty && unset}
        <MashyUnset leave={() => void close()} />
      {:else if empty}
        <div class="mashy-hello">
          <img src={asset("mashy.png")} alt="" />
          <p>Hi, I’m Mashy. Ask me about anything in your past chats{openChat ? ", or about the chat you have open" : ""}.</p>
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
        <p class="mashy-wait">
          <span class="sr-only" role="status">Searching your history…</span>
          <span class="mashy-ring" aria-hidden="true"></span>
          {#key waited}<span class="mashy-phrase" aria-hidden="true">{waitingPhrase(waited)}</span>{/key}
        </p>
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
      <label class="sr-only" for="mashy-question">Ask Mashy about your past chats</label>
      <textarea
        id="mashy-question"
        rows="1"
        enterkeyhint="send"
        autocomplete="off"
        spellcheck="false"
        {...uncorrected}
        disabled={unset}
        placeholder={unset ? "Mashy isn’t set up yet" : mashy.busy ? "Mashy is answering…" : "Ask Mashy about your past chats"}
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
    <img src={asset("mashy.png")} alt="" />Ask Mashy
  </button>
{/if}
<MashyButton ontoggle={() => void (mashy.open ? close() : open())} />
