/**
 * The quick search panel the desktop app shows from the menu bar (#/quick):
 * what it lists, where its rows lead, and how it closes. It reuses the
 * dashboard's live search, chat list and links; this file only decides what
 * the panel does with them.
 */

import { searchHref } from "./route.svelte";
import { shareLink } from "./shareLink";
import type { Status } from "./status";
import type { ChatSummary, SearchHit } from "./types";

/** How many rows the panel shows. */
const QUICK_ROWS = 5;

/** One row: a chat, at the message that matched when there was a search. */
export interface QuickRow {
  readonly chat: ChatSummary;
  readonly messageId: string;
  readonly passage: string;
}

/** What a query needs before the panel searches instead of listing recent chats. */
export function searching(query: string): boolean {
  return query.trim().length >= 2;
}

/** The rows for a query: recent chats until the reader has typed, then matches. */
export function quickRows(
  query: string,
  recent: readonly ChatSummary[],
  found: readonly SearchHit[],
): QuickRow[] {
  if (!searching(query))
    return recent.slice(0, QUICK_ROWS).map((chat) => ({ chat, messageId: "", passage: "" }));
  return found.slice(0, QUICK_ROWS).map((hit) => ({
    chat: hit.chat,
    messageId: hit.messageId,
    passage: hit.before,
  }));
}

/** The selection after moving `step` rows, staying on the list. */
export function moveSelection(current: number, step: number, rows: number): number {
  if (rows === 0) return 0;
  return Math.min(rows - 1, Math.max(0, current + step));
}

/**
 * Where a row leads. In the desktop app that is a mash:// link, which the app
 * opens in its main window and then closes the panel; in a browser it is the
 * dashboard's own chat page.
 */
export function rowTarget(row: QuickRow, desktop: boolean): string {
  const route = rowRoute(row);
  return desktop ? shareLink(route, "", true) : route;
}

/**
 * The dashboard route of a row's chat. A recent chat has no message to jump
 * to, so its link names none rather than carrying an empty `message=`.
 */
export function rowRoute(row: QuickRow): string {
  const params = new URLSearchParams({ node: row.chat.machine });
  if (row.messageId) params.set("message", row.messageId);
  return `#/chat/${encodeURIComponent(row.chat.id)}?${params}`;
}

/**
 * The Memory page's filter for what was saved from a chat, as the chat page
 * builds it, preserving the originating machine.
 */
export function chatMemoryParams(chat: {
  readonly id: string;
  readonly machine: string;
}): URLSearchParams {
  return new URLSearchParams({
    chat: chat.id,
    node: chat.machine,
  });
}

/** Ragabond's full search for the same words: other machines, identifiers, meaning. */
export function fullSearchTarget(query: string, desktop: boolean): string {
  const route = searchHref(query.trim() ? { q: query.trim() } : {});
  return desktop ? shareLink(route, "", true) : route;
}

/** Pages of the main window the panel opens: its own routes in a browser. */
export function pageTarget(route: string, desktop: boolean): string {
  return desktop ? shareLink(route, "", true) : route;
}

/**
 * The panel's keyboard shortcuts as the platform writes them. The keys work
 * with either Command or Control everywhere; only the label differs, since
 * Windows and Linux have no Command key.
 */
export interface QuickKeys {
  readonly everywhere: string;
  readonly open: string;
  readonly settings: string;
  readonly actions: string;
  readonly copy: string;
  /** The modifier's name for `aria-keyshortcuts`. */
  readonly modifier: "Meta" | "Control";
}

export function quickKeys(platform: string): QuickKeys {
  return /mac|iphone|ipad/i.test(platform)
    ? { everywhere: "⌘↵", open: "⌘O", settings: "⌘,", actions: "⌘K", copy: "⌘C", modifier: "Meta" }
    : {
        everywhere: "Ctrl+Enter",
        open: "Ctrl+O",
        settings: "Ctrl+,",
        actions: "Ctrl+K",
        copy: "Ctrl+C",
        modifier: "Control",
      };
}

/**
 * A shortcut as the keys drawn on separate keycaps: `⌘K` is ⌘ and K, and
 * `Ctrl+Enter` is Ctrl and Enter.
 */
export function keycaps(shortcut: string): string[] {
  return shortcut.length > 1 && shortcut.includes("+")
    ? shortcut.split(/\+(?=.)/)
    : Array.from(shortcut);
}

/** A shortcut for `aria-keyshortcuts`: `Control+Enter`, `Meta+K`. */
export function ariaShortcut(shortcut: string, modifier: QuickKeys["modifier"]): string {
  const [first = "", ...rest] = keycaps(shortcut);
  const named = (key: string) => (key === "↵" ? "Enter" : key);
  return [/^(⌘|Ctrl)$/.test(first) ? modifier : named(first), ...rest.map(named)].join("+");
}

/**
 * The suggestions under the chats: Ragabond's own pages the panel can open. Full
 * search (every machine, by meaning too) comes first, and takes the typed
 * words with it; Memory and Machines are offered before anything is typed.
 */
export interface QuickCommand {
  readonly id: "everywhere" | "memory" | "machines";
  readonly title: string;
  readonly target: string;
  /** The shortcut that runs it from anywhere in the panel, as {@link QuickKeys} writes it. */
  readonly shortcut?: string;
}

export function quickCommands(query: string, desktop: boolean, keys: QuickKeys): QuickCommand[] {
  const everywhere: QuickCommand = {
    id: "everywhere",
    title: "Search everywhere",
    target: fullSearchTarget(query, desktop),
    shortcut: keys.everywhere,
  };
  if (searching(query)) return [everywhere];
  return [
    everywhere,
    { id: "memory", title: "Open Memory", target: pageTarget("#/records?", desktop) },
    { id: "machines", title: "Machines", target: pageTarget("#/machines", desktop) },
  ];
}

/** The platform the browser reports, for {@link quickKeys}. */
export function browserPlatform(scope: object = globalThis): string {
  const nav = (
    scope as { navigator?: { platform?: string; userAgentData?: { platform?: string } } }
  ).navigator;
  return nav?.userAgentData?.platform || nav?.platform || "";
}

/** What the panel says when there are no chats to list, and the step it offers. */
export interface QuickEmpty {
  readonly text: string;
  readonly action?: { readonly label: string; readonly route: "#/" | "#/settings" | "#/setup" };
}

/**
 * The next step for a machine with no chats yet, from `mash status`: set Ragabond
 * up, wait for the watcher's first pass, index (Settings says how), or connect
 * an agent whose chats Ragabond can read. Without status it says only that there
 * are none.
 */
export function quickEmpty(status: Status | undefined): QuickEmpty {
  if (!status) return { text: "No chats yet." };
  if (!status.configuration.loaded)
    return {
      text: "Ragabond isn’t set up on this machine yet.",
      action: { label: "Open Ragabond to set up", route: "#/setup" },
    };
  if (status.server?.state !== "ready")
    return {
      text: "The Ragabond server is unavailable.",
      action: { label: "Check the connection", route: "#/settings" },
    };
  if ((status.uploads?.pending_sources ?? 0) > 0 || status.watching)
    return { text: "Ragabond is uploading your chats. They’ll appear here shortly." };
  return {
    text: "No chats are indexed yet.",
    action: { label: "Choose histories to upload", route: "#/setup" },
  };
}

/**
 * The footer's account of search on this machine: a dot and a few words.
 * `ready` is green, `busy` amber (search works partly, or will soon), and
 * `problem` red (the panel cannot search); `checking` has no colour yet.
 */
export interface QuickStatus {
  readonly tone: "ready" | "busy" | "problem" | "checking";
  readonly label: string;
}

/**
 * Service readiness, upload progress and known history counts from `mash status`.
 */
export function quickStatus(status: Status | undefined, failed: boolean): QuickStatus {
  if (failed) return { tone: "problem", label: "Search unavailable" };
  if (!status) return { tone: "checking", label: "Checking…" };
  if (!status.configuration.loaded) return { tone: "busy", label: "Not set up" };
  if (status.server?.state !== "ready") return { tone: "problem", label: "Server unavailable" };
  if (status.uploadError) return { tone: "problem", label: "Upload status unavailable" };
  if ((status.uploads?.pending_sources ?? 0) > 0)
    return { tone: "busy", label: "Uploading history…" };
  if (!status.ready) return { tone: "busy", label: "Search catching up…" };
  if (status.chats === null) return { tone: "checking", label: "Checking history…" };
  const chats = status.chats === 1 ? "1 chat" : `${status.chats.toLocaleString()} chats`;
  return { tone: "ready", label: `Ready · ${chats}` };
}

/**
 * Hide the panel. The app lets the dashboard ask for exactly this in the
 * panel's window (desktop/src-tauri/capabilities/quick.json); elsewhere there
 * is no panel to hide.
 */
export function hidePanel(scope: object = globalThis): void {
  const internals = (scope as { __TAURI_INTERNALS__?: { invoke?: Invoke } }).__TAURI_INTERNALS__;
  void internals?.invoke?.("plugin:window|hide", {}).catch(() => {});
}

type Invoke = (command: string, args: object) => Promise<unknown>;
