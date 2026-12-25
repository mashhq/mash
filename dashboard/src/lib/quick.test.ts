import { describe, expect, it } from "vitest";
import {
  ariaShortcut,
  browserPlatform,
  fullSearchTarget,
  hidePanel,
  keycaps,
  moveSelection,
  pageTarget,
  quickCommands,
  quickEmpty,
  quickKeys,
  quickRows,
  quickStatus,
  rowRoute,
  rowTarget,
  searching,
} from "./quick";
import type { Status } from "./status";
import type { ChatSummary } from "./types";

const chat = (id: string): ChatSummary => ({
  id,
  title: `Chat ${id}`,
  agent: "codex",
  machine: "laptop",
  project: "/work",
  projectKey: "/work",
  projectName: "work",
  updatedAt: "",
});

describe("the quick search panel", () => {
  it("lists recent chats until two letters are typed, then matches", () => {
    const recent = ["a", "b", "c", "d", "e", "f"].map(chat);
    const found = [
      { chat: chat("m"), messageId: "m-3", before: "the passage", match: "", after: "" },
    ];
    expect(searching("d")).toBe(false);
    expect(quickRows("d", recent, found).map((row) => row.chat.id)).toEqual([
      "a",
      "b",
      "c",
      "d",
      "e",
    ]);
    expect(quickRows(" de ", recent, found)).toEqual([
      { chat: chat("m"), messageId: "m-3", passage: "the passage" },
    ]);
    expect(quickRows("zz", recent, [])).toEqual([]);
  });

  it("keeps the selection on the list", () => {
    expect(moveSelection(0, -1, 3)).toBe(0);
    expect(moveSelection(1, 1, 3)).toBe(2);
    expect(moveSelection(2, 1, 3)).toBe(2);
    expect(moveSelection(4, 1, 0)).toBe(0);
  });

  it("opens rows and pages as mash:// links in the desktop app, as routes in a browser", () => {
    const row = { chat: chat("c/1"), messageId: "m 2", passage: "" };
    expect(rowTarget(row, true)).toBe("mash://chat/c%2F1?node=laptop&message=m+2");
    expect(rowTarget(row, false)).toBe("#/chat/c%2F1?node=laptop&message=m+2");
    expect(fullSearchTarget(" checkout ", true)).toBe("mash://search?q=checkout");
    expect(fullSearchTarget("", false)).toBe("#/search");
    expect(pageTarget("#/settings", true)).toBe("mash://settings");
    expect(pageTarget("#/", true)).toBe("mash://");
    expect(pageTarget("#/setup", false)).toBe("#/setup");
  });

  it("leaves the message out of a recent chat's link", () => {
    const recent = { chat: chat("c1"), messageId: "", passage: "" };
    expect(rowRoute(recent)).toBe("#/chat/c1?node=laptop");
    expect(rowTarget(recent, true)).toBe("mash://chat/c1?node=laptop");
  });

  it("writes shortcuts with Command on Apple platforms and Ctrl elsewhere", () => {
    expect(quickKeys("MacIntel")).toEqual({
      everywhere: "⌘↵",
      open: "⌘O",
      settings: "⌘,",
      actions: "⌘K",
      copy: "⌘C",
      modifier: "Meta",
    });
    expect(quickKeys("macOS").open).toBe("⌘O");
    expect(quickKeys("Win32")).toEqual({
      everywhere: "Ctrl+Enter",
      open: "Ctrl+O",
      settings: "Ctrl+,",
      actions: "Ctrl+K",
      copy: "Ctrl+C",
      modifier: "Control",
    });
    expect(quickKeys("Linux x86_64").modifier).toBe("Control");
    expect(quickKeys("").modifier).toBe("Control");
    expect(browserPlatform({ navigator: { userAgentData: { platform: "macOS" } } })).toBe("macOS");
    expect(
      browserPlatform({ navigator: { userAgentData: { platform: "" }, platform: "Win32" } }),
    ).toBe("Win32");
    expect(browserPlatform({})).toBe("");
  });

  it("offers the next step when there are no chats yet", () => {
    const base = {
      ready: true,
      chats: 0,
      server: { state: "ready" },
      uploads: null,
      uploadError: null,
      watching: false,
      configuration: { loaded: true },
    } as unknown as Status;
    const at = (change: object) => quickEmpty({ ...base, ...change } as Status);
    expect(quickEmpty(undefined)).toEqual({ text: "No chats yet." });
    expect(at({ ready: false, configuration: { loaded: false } }).action).toEqual({
      label: "Open Ragabond to set up",
      route: "#/setup",
    });
    expect(at({ ready: false, watching: true }).action).toBeUndefined();
    expect(at({ server: { state: "unavailable" } }).action?.route).toBe("#/settings");
    expect(at({}).action).toEqual({ label: "Choose histories to upload", route: "#/setup" });
  });

  it("separates service readiness, uploads and search freshness", () => {
    const base = {
      ready: true,
      chats: 1073,
      server: { state: "ready" },
      uploads: null,
      uploadError: null,
      watching: false,
      configuration: { loaded: true },
    } as unknown as Status;
    const at = (change: object) => quickStatus({ ...base, ...change } as Status, false);
    expect(at({})).toEqual({ tone: "ready", label: "Ready · 1,073 chats" });
    expect(at({ chats: 1 }).label).toBe("Ready · 1 chat");
    expect(at({ uploads: { pending_sources: 2 } })).toEqual({
      tone: "busy",
      label: "Uploading history…",
    });
    expect(at({ ready: false })).toEqual({ tone: "busy", label: "Search catching up…" });
    expect(at({ server: { state: "unavailable" } })).toEqual({
      tone: "problem",
      label: "Server unavailable",
    });
    expect(at({ uploadError: "Queue is busy" }).label).toBe("Upload status unavailable");
    expect(at({ chats: null }).label).toBe("Checking history…");
    expect(at({ ready: false, configuration: { loaded: false } })).toEqual({
      tone: "busy",
      label: "Not set up",
    });
    expect(quickStatus(undefined, true).tone).toBe("problem");
    expect(quickStatus(undefined, false)).toEqual({ tone: "checking", label: "Checking…" });
  });

  it("draws a shortcut as one keycap per key, and names it for assistive technology", () => {
    expect(keycaps("⌘K")).toEqual(["⌘", "K"]);
    expect(keycaps("⌘↵")).toEqual(["⌘", "↵"]);
    expect(keycaps("Ctrl+Enter")).toEqual(["Ctrl", "Enter"]);
    expect(keycaps("Ctrl+,")).toEqual(["Ctrl", ","]);
    expect(keycaps("↵")).toEqual(["↵"]);
    expect(ariaShortcut("⌘↵", "Meta")).toBe("Meta+Enter");
    expect(ariaShortcut("Ctrl+K", "Control")).toBe("Control+K");
  });

  it("suggests full search, Memory and Machines, and only full search once typing", () => {
    const keys = quickKeys("Linux");
    expect(quickCommands("", false, keys).map((command) => command.target)).toEqual([
      "#/search",
      "#/records?",
      "#/machines",
    ]);
    const typed = quickCommands("deploy", true, keys);
    expect(typed).toHaveLength(1);
    expect(typed[0]).toMatchObject({
      title: "Search everywhere",
      target: "mash://search?q=deploy",
      shortcut: "Ctrl+Enter",
    });
  });

  it("asks the app to hide its window, and does nothing in a browser", async () => {
    const calls: string[] = [];
    hidePanel({ __TAURI_INTERNALS__: { invoke: async (command: string) => calls.push(command) } });
    hidePanel({});
    await Promise.resolve();
    expect(calls).toEqual(["plugin:window|hide"]);
  });
});
