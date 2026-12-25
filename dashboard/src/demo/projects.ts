import type { Answer, Changed, Sent, Wire } from "../lib/routes";
import { chats } from "./history";
import { records } from "./records";
import type { DemoChat } from "./writing";

// The demo's projects. The storefront was renamed (its earlier address is
// joined to it, as Ragabond joins a rename by itself), the billing service has
// worktrees, the runbooks are a folder with no repository that someone named
// and joined a second folder to, and one scratch folder is in no project.
// Changes made on the page are kept until it is reloaded.

type Identifier = Wire["ProjectIdentifier"];
type Colour = Wire["ProjectColour"];
type Icon = Wire["TopicIcon"];
interface Described {
  readonly name: string;
  readonly colour: Colour | null;
  readonly icon: Icon | null;
}
interface Alias {
  readonly identifier: Identifier;
  readonly project: string;
  readonly source: "detected" | "confirmed";
  readonly daysAgo: number;
}

const DAY = 86_400_000;
const initialDescribed: Readonly<Record<string, Described>> = {
  "github.com/harbor-goods/storefront": { name: "storefront", colour: "chart-1", icon: "layout" },
  "github.com/harbor-goods/billing-service": {
    name: "billing-service",
    colour: "chart-4",
    icon: "credit-card",
  },
  "github.com/harbor-goods/mobile-app": {
    name: "mobile-app",
    colour: "chart-2",
    icon: "device-mobile",
  },
  "build-box:/srv/runbooks": { name: "Runbooks", colour: "chart-6", icon: "book-open" },
};
const initialAliases: readonly Alias[] = [
  {
    identifier: { kind: "repository", address: "github.com/sam/storefront" },
    project: "github.com/harbor-goods/storefront",
    source: "detected",
    daysAgo: 30,
  },
  {
    identifier: { kind: "folder", node_id: "laptop", path: "/home/sam/notes/runbooks" },
    project: "build-box:/srv/runbooks",
    source: "confirmed",
    daysAgo: 9,
  },
];
let described = new Map(Object.entries(initialDescribed));
let aliases = [...initialAliases];
// Memories moved on this page: their new scope, by ID.
const moved = new Map<string, Wire["Scope"]>();

/** Puts the projects back as they were, as a reload does. */
export function resetProjects(): void {
  described = new Map(Object.entries(initialDescribed));
  aliases = [...initialAliases];
  moved.clear();
}

const keyOf = (identifier: Identifier) =>
  identifier.kind === "folder" ? `${identifier.node_id}:${identifier.path}` : identifier.address;
/** An address in Ragabond's one spelling, such as `github.com/owner/name`. */
function address(repository: string): string {
  return repository
    .replace(/^[a-z+]+:\/\//, "")
    .replace(/\.git$/, "")
    .toLowerCase();
}
/** Follows the aliases from an address or a folder to its project. */
function resolve(key: string): string {
  let current = key;
  for (let hop = 0; hop < 16; hop += 1) {
    const next = aliases.find((alias) => keyOf(alias.identifier) === current)?.project;
    if (!next || next === current) return current;
    current = next;
  }
  return current;
}
const nameOf = (key: string) =>
  described.get(key)?.name ?? key.split(/[\\/]/).filter(Boolean).at(-1) ?? key;

/** A chat's project, as the service names it. */
export function chatProject(chat: DemoChat): { project_key: string; project_name: string } {
  const key = resolve(
    chat.repository ? address(chat.repository) : `${chat.machine}:${chat.project}`,
  );
  return { project_key: key, project_name: nameOf(key) };
}

/** The scope a memory is under now: moved on this page, or as it was saved. */
export function scopeOf(entry: (typeof records)[number]): Wire["Scope"] {
  return (
    moved.get(entry.id) ??
    (entry.project ? { kind: "repository", identity: entry.project } : { kind: "personal" })
  );
}
function scopeKey(scope: Wire["Scope"], machine: string): string | null {
  if (scope.kind === "repository") return resolve(address(scope.identity));
  if (scope.kind === "local_project") return resolve(`${machine}:${scope.path}`);
  return null;
}
/** The project a memory belongs to, as a record names it. */
export function recordProject(
  entry: (typeof records)[number],
  machine: string,
): Wire["ProjectReference"] | undefined {
  const key = scopeKey(scopeOf(entry), machine);
  if (!key) return undefined;
  const style = described.get(key);
  return {
    key,
    name: nameOf(key),
    ...(style?.colour ? { colour: style.colour } : {}),
    ...(style?.icon ? { icon: style.icon } : {}),
  };
}
const machineOf = (entry: (typeof records)[number]) =>
  chats.find((chat) => chat.id === entry.source.chat)?.machine ?? "laptop";

function listing(now: number): Answer<"/api/projects">["projects"] {
  const keys = new Set<string>([
    ...described.keys(),
    ...aliases.map((alias) => resolve(alias.project)),
    ...records.flatMap((entry) => scopeKey(scopeOf(entry), machineOf(entry)) ?? []),
  ]);
  return [...keys].map((key) => {
    const style = described.get(key);
    return {
      key,
      name: nameOf(key),
      ...(style?.colour ? { colour: style.colour } : {}),
      ...(style?.icon ? { icon: style.icon } : {}),
      aliases: aliases
        .filter((alias) => keyOf(alias.identifier) !== key && resolve(alias.project) === key)
        .map((alias) => ({
          identifier: alias.identifier,
          source: alias.source,
          created_at: Math.round(now - alias.daysAgo * DAY),
        })),
      chats: chats.filter((chat) => chatProject(chat).project_key === key).length,
      records: records.filter((entry) => scopeKey(scopeOf(entry), machineOf(entry)) === key).length,
    };
  });
}
/** Names the projects' names, styles and aliases, as the dashboard's does. */
function revision(): string {
  const text = JSON.stringify([
    [...described],
    aliases.map((alias) => [keyOf(alias.identifier), alias.project]),
  ]);
  let hash = 5381;
  for (const character of text) hash = ((hash * 33) ^ character.charCodeAt(0)) >>> 0;
  return `demo-${hash.toString(16)}`;
}

export function projectsAnswer(now: number): Answer<"/api/projects"> {
  return { projects: listing(now), revision: revision(), editable: true };
}

/** A change made on the page, held to the projects it read. */
export function changeProject(
  sent: Sent<"/api/projects/change">,
): Changed<"/api/projects/change"> | string {
  const confirm = sent.move?.confirm;
  if ((sent.change || confirm) && sent.revision !== revision())
    return "The projects changed since this page read them; nothing was changed.";
  const change = sent.change;
  if (change?.action === "join") {
    const key = keyOf(change.identifier);
    aliases = [
      ...aliases.filter((alias) => keyOf(alias.identifier) !== key),
      {
        identifier: change.identifier,
        project: keyOf(change.project),
        source: "confirmed",
        daysAgo: 0,
      },
    ];
    return { changed: { changed: true } };
  }
  if (change?.action === "detach") {
    const key = keyOf(change.identifier);
    aliases = aliases.filter((alias) => keyOf(alias.identifier) !== key);
    return { changed: { changed: true } };
  }
  if (change?.action === "describe") {
    const key = keyOf(change.project);
    described.set(key, {
      name: change.name ?? nameOf(key),
      colour: change.colour,
      icon: change.icon,
    });
    return { changed: { changed: true } };
  }
  if (!sent.move) return "Send one change or one move.";
  const request = sent.move;
  const from = request.from ? scopeKey(request.from, "laptop") : null;
  const chosen = records.filter(
    (entry) =>
      (from === null || scopeKey(scopeOf(entry), machineOf(entry)) === from) &&
      (!request.kind || entry.kind === request.kind),
  );
  const ids = chosen.map((entry) => entry.id).join(",");
  const answer: Wire["RecordMoved"] = {
    to: request.to,
    records: chosen.map((entry) => ({
      node_id: machineOf(entry),
      id: entry.id,
      kind: entry.kind,
      scope: scopeOf(entry),
      revision: 1,
    })),
    decisions: chosen.filter((entry) => entry.kind === "decision").length,
    preferences: chosen.filter((entry) => entry.kind === "preference").length,
    notes: 0,
    elsewhere: 0,
    revision: `move-${ids}`,
    moved: false,
  };
  if (!confirm) return { moved: answer };
  if (confirm !== answer.revision)
    return "The records this move selects changed since its preview; preview it again.";
  for (const entry of chosen) moved.set(entry.id, request.to);
  return { moved: { ...answer, moved: true } };
}
