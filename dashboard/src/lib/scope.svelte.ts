// Machine filters over the history held by the configured Mash server.
//
// One choice covers the overview, chats, search, memory, projects and agents,
// so a page never quietly mixes sources. The choice lives in the address as
// `scope=` when it is set, and is remembered per browser; with neither, it
// shows all machines. Earlier local filters resolve to this machine's ID.
import type { Catalog } from "./api";
import type { ChatSummary } from "./types";

export type Scope = { readonly kind: "all" } | { readonly kind: "node"; readonly node: string };

const KEY = "mash.scope";

export function parseScope(text: string | null | undefined, machine?: string): Scope | null {
  if (text === "local" && machine) return { kind: "node", node: machine };
  if (text === "all") return { kind: "all" };
  if (text?.startsWith("node:") && text.length > 5) return { kind: "node", node: text.slice(5) };
  return null;
}
export function scopeText(scope: Scope): string {
  return scope.kind === "node" ? `node:${scope.node}` : scope.kind;
}
export function sameScope(a: Scope, b: Scope): boolean {
  return scopeText(a) === scopeText(b);
}

/** Whether a chat belongs to the selected machines. */
export function inScope(chat: ChatSummary, scope: Scope): boolean {
  if (scope.kind === "all") return true;
  return chat.machine === scope.node;
}

/** A catalogue narrowed to a scope. Counts and filter choices follow it. */
export function scopeCatalog(catalog: Catalog, scope: Scope): Catalog {
  if (scope.kind === "all") return catalog;
  const kept = (chat: ChatSummary) => inScope(chat, scope);
  return {
    ...catalog,
    chats: catalog.chats.filter(kept),
    all: catalog.all.filter(kept),
  };
}

/** The menu's and pill's name for a scope, such as "All machines". */
export function scopeName(scope: Scope): string {
  if (scope.kind === "all") return "All machines";
  return scope.node;
}

/** One sentence on what a scope includes, said under a page's title. */
export function scopeSentence(scope: Scope): string {
  return scope.kind === "all"
    ? "History from all machines connected to your Mash server."
    : `History from ${scope.node}.`;
}

function stored(): string | null {
  try {
    return globalThis.localStorage?.getItem(KEY) ?? null;
  } catch {
    return null;
  }
}
function fromAddress(): string | null {
  const hash = globalThis.location?.hash ?? "";
  return new URLSearchParams(hash.split("?")[1]).get("scope");
}

/** The hash without its `scope=`, which the pages never see. */
export function withoutScope(hash: string): string {
  const [path, search] = hash.split("?", 2);
  if (search === undefined) return hash;
  const params = new URLSearchParams(search);
  if (!params.has("scope")) return hash;
  params.delete("scope");
  return params.size ? `${path}?${params}` : (path ?? "");
}

class ScopeState {
  /** The reader's choice; null until they make one, which means the default. */
  #value = $state<string | null>(fromAddress() ?? stored());

  resolve(machine?: string): Scope | null {
    if (this.#value === "local" && !machine) return null;
    return parseScope(this.#value, machine) ?? { kind: "all" };
  }

  constructor() {
    // A shared link's scope is adopted, and remembered like a choice.
    const adopt = () => {
      const linked = fromAddress();
      if (linked !== null) this.#value = linked;
    };
    globalThis.addEventListener?.("hashchange", adopt);
    globalThis.addEventListener?.("popstate", adopt);
    globalThis.addEventListener?.("mash:navigate", adopt);
  }

  /** Choose a scope; it is written into the address so the page can be shared. */
  choose(scope: Scope, writeAddress = true): void {
    this.#value = scopeText(scope);
    try {
      globalThis.localStorage?.setItem(KEY, scopeText(scope));
    } catch {
      // Private windows may refuse storage; the address still carries it.
    }
    if (!writeAddress || !globalThis.location) return;
    const hash = withoutScope(location.hash || "#/");
    const [path, search] = hash.split("?", 2);
    const params = new URLSearchParams(search ?? "");
    params.set("scope", scopeText(scope));
    history.replaceState(null, "", `${path === "#" || !path ? "#/" : path}?${params}`);
  }
}

export const scope = new ScopeState();
