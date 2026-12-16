// Hash routes keep the static bundle servable from any path: #/ and #/chat/<id>.
import type { ReferenceKind } from "./references";
import { withoutScope } from "./scope.svelte";

export type Route =
  | { readonly page: "overview" }
  | { readonly page: "insights"; readonly params: string }
  /** The graph explorer, centred on the node its parameters name, if any. */
  | { readonly page: "graph"; readonly params: string }
  /** Chats and search share one page: an empty query lists chats. */
  | { readonly page: "search"; readonly params: string }
  | { readonly page: "history" }
  /** Bulk export of the chats a set of filters matches. */
  | { readonly page: "export"; readonly params: string }
  | { readonly page: "projects" }
  | { readonly page: "project"; readonly name: string }
  | { readonly page: "agents" }
  | { readonly page: "agent"; readonly agent: string }
  | { readonly page: "machines" }
  | { readonly page: "machine"; readonly id: string }
  | { readonly page: "services"; readonly params: string }
  /** An empty action is the list of fleet actions. */
  | { readonly page: "fleet"; readonly action: string }
  | { readonly page: "console" }
  /** A section, such as "assistant", is scrolled into view. */
  | { readonly page: "settings"; readonly section?: string }
  /** First-run setup: the questions `mash init` asks. */
  | { readonly page: "setup" }
  /** The desktop app's quick search panel, shown alone from the menu bar. */
  | { readonly page: "quick" }
  | { readonly page: "records"; readonly params: string }
  /** The memories that need the reader: the "Needs you" queue. */
  | { readonly page: "review" }
  | { readonly page: "record"; readonly id: string; readonly node: string; readonly back: string }
  | {
      readonly page: "chat";
      readonly id: string;
      readonly node: string;
      readonly message: string;
      /** The chat's trace is shown in place of its transcript. */
      readonly trace?: true;
    }
  /** Every chat that touched one pull request, issue, commit or file. */
  | {
      readonly page: "reference";
      readonly kind: ReferenceKind;
      readonly key: string;
      /** For a file: the one repository it is shown in; empty for all. */
      readonly repository: string;
    }
  | { readonly page: "missing" };

const plain = {
  "#/history": { page: "history" },
  "#/projects": { page: "projects" },
  "#/agents": { page: "agents" },
  "#/machines": { page: "machines" },
  "#/console": { page: "console" },
  "#/settings": { page: "settings" },
  "#/setup": { page: "setup" },
  "#/quick": { page: "quick" },
  "#/fleet": { page: "fleet", action: "" },
  "#/records/review": { page: "review" },
  // Earlier dashboards linked these; they now live on other pages.
  "#/status": { page: "services", params: "" },
  "#/continue": { page: "history" },
  "#/recent": { page: "search", params: "" },
} as const satisfies Record<string, Route>;

const referenceKinds: readonly string[] = ["pull_request", "issue", "commit", "file"];
const isKind = (value: string): value is ReferenceKind => referenceKinds.includes(value);

function query(hash: string): URLSearchParams {
  return new URLSearchParams(hash.split("?")[1]);
}
function segment(hash: string, prefix: string): string | undefined {
  if (!hash.startsWith(prefix)) return undefined;
  const value = hash.slice(prefix.length).split(/[?#]/)[0];
  return value ? decodeURIComponent(value) : undefined;
}

export function parseRoute(address: string): Route {
  // The viewing scope applies to every page, so no page reads it as its own.
  const hash = withoutScope(address);
  if (hash === "" || hash === "#" || hash === "#/") return { page: "overview" };
  try {
    if (hash in plain) return plain[hash as keyof typeof plain];
    if (/^#\/recent\?/.test(hash)) return { page: "search", params: "" };
    if (/^#\/settings\?/.test(hash)) {
      const section = query(hash).get("section");
      return section ? { page: "settings", section } : { page: "settings" };
    }
    for (const page of ["services", "search", "records", "export", "insights", "graph"] as const)
      if (new RegExp(`^#/${page}(?:\\?|$)`).test(hash))
        return { page, params: query(hash).toString() };
    if (/^#\/project\?/.test(hash)) {
      const name = query(hash).get("name");
      return name === null ? { page: "missing" } : { page: "project", name };
    }
    const agent = segment(hash, "#/agent/");
    if (agent) return { page: "agent", agent };
    const machine = segment(hash, "#/machine/");
    if (machine) return { page: "machine", id: machine };
    const action = segment(hash, "#/fleet/");
    if (action) return { page: "fleet", action };
    const params = query(hash);
    const record = segment(hash, "#/record/");
    if (record) {
      const back = params.get("back") ?? "";
      return {
        page: "record",
        id: record,
        node: params.get("node") ?? "",
        back: /^#\/records(?:\?|$)/.test(back) ? back : "#/records",
      };
    }
    const reference = segment(hash, "#/ref/");
    if (reference) {
      const [kind = "", ...rest] = reference.split("/");
      const key = rest.join("/");
      return isKind(kind) && key
        ? { page: "reference", kind, key, repository: params.get("repo") ?? "" }
        : { page: "missing" };
    }
    const chat = segment(hash, "#/chat/");
    if (chat)
      return {
        page: "chat",
        id: chat,
        node: params.get("node") ?? "",
        message: params.get("message") ?? "",
        ...(params.get("view") === "trace" ? { trace: true as const } : {}),
      };
  } catch {
    // A malformed escape in a pasted link is an unknown page, not a crash.
  }
  return { page: "missing" };
}

export function chatHref(id: string, node = "", message = ""): string {
  return `#/chat/${encodeURIComponent(id)}?${new URLSearchParams({ node, message })}`;
}
/** A chat's trace; `message` is where its transcript is opened again. */
export function traceHref(id: string, node = "", message = ""): string {
  return `${chatHref(id, node, message)}&view=trace`;
}
/** A reference's page; a file's may name the one repository it is shown in. */
export function referenceHref(kind: ReferenceKind, key: string, repository = ""): string {
  const at = `#/ref/${kind}/${encodeURIComponent(key)}`;
  return repository ? `${at}?${new URLSearchParams({ repo: repository })}` : at;
}
export function settingsHref(section = ""): string {
  return section ? `#/settings?${new URLSearchParams({ section })}` : "#/settings";
}
export function searchHref(filters: Record<string, string> = {}): string {
  const params = new URLSearchParams(filters);
  return params.size ? `#/search?${params}` : "#/search";
}
export function projectHref(name: string): string {
  return `#/project?${new URLSearchParams({ name })}`;
}
export function agentHref(agent: string): string {
  return `#/agent/${encodeURIComponent(agent)}`;
}
export function machineHref(id: string): string {
  return `#/machine/${encodeURIComponent(id)}`;
}
export function fleetHref(action = ""): string {
  return action ? `#/fleet/${encodeURIComponent(action)}` : "#/fleet";
}
export function recordsHref(params = new URLSearchParams()): string {
  return `#/records?${params}`;
}
export function recordHref(id: string, node = "", back = "#/records"): string {
  return `#/record/${encodeURIComponent(id)}?${new URLSearchParams({ node, back })}`;
}

class Router {
  current = $state<Route>(parseRoute(globalThis.location?.hash ?? ""));
  /** The page shown before this one in this visit, if any: what a phone's
   * back button in a chat's header names. */
  previous = $state<Route | undefined>(undefined);

  constructor() {
    const update = () => {
      const next = parseRoute(location.hash);
      if (JSON.stringify(next) !== JSON.stringify(this.current)) this.previous = this.current;
      this.current = next;
    };
    globalThis.addEventListener?.("mash:navigate", update);
    globalThis.addEventListener?.("popstate", update);
    globalThis.addEventListener?.("hashchange", update);
  }
}

export const router = new Router();
