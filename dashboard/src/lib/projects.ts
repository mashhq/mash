// The group's projects as the service keeps them: a name, a colour and an
// icon the person chose, and what else each project is known by (its
// aliases). A project's key is its repository address in one spelling, or a
// folder on one machine (`machine:/path`). Membership is worked out when it is
// read, so joining and detaching never rewrite a chat or a memory. Changes go
// through one guarded route (crates/mash-dash's project_changes.rs), which
// holds them to the projects as the page read them.

import { queryOptions } from "@tanstack/svelte-query";
import type { Group } from "./browse";
import { stableRead } from "./queries";
import type { Answer, Sent, Wire } from "./routes";
import { get } from "./services.svelte";
import { check } from "./session.svelte";
import type { PaletteTint } from "./topicIcons";
import { send } from "./transport";

type Listing = Answer<"/api/projects">;
export type Identifier = Wire["ProjectIdentifier"];
export type Colour = Wire["ProjectColour"];
export type Scope = Wire["Scope"];

interface Alias {
  readonly identifier: Identifier;
  /** `detected` for a rename Mash saw; `confirmed` for one the person made. */
  readonly source: "detected" | "confirmed";
  readonly createdAt: number;
}
export interface Project {
  readonly key: string;
  readonly name: string;
  readonly colour: Colour | null;
  readonly icon: string | null;
  readonly aliases: readonly Alias[];
  /** Chats and memories under the key or any alias, across the group. */
  readonly chats: number;
  readonly records: number;
}
export interface Projects {
  readonly projects: readonly Project[];
  /** Names the projects as read; a change states it. */
  readonly revision: string;
  /** Whether this dashboard takes a change. */
  readonly editable: boolean;
}

export const colours: readonly Colour[] = [
  "chart-1",
  "chart-2",
  "chart-3",
  "chart-4",
  "chart-5",
  "chart-6",
  "chart-7",
  "chart-8",
];

export function parseProjects(answer: Listing): Projects {
  return {
    projects: answer.projects.map((project) => ({
      key: project.key,
      name: project.name,
      colour: project.colour ?? null,
      icon: project.icon ?? null,
      aliases: project.aliases.map((alias) => ({
        identifier: alias.identifier,
        source: alias.source,
        createdAt: alias.created_at,
      })),
      chats: project.chats,
      records: project.records,
    })),
    revision: answer.revision,
    editable: answer.editable,
  };
}

export const projectsOptions = queryOptions({
  ...stableRead,
  queryKey: ["projects"],
  queryFn: async ({ signal }) => parseProjects(await get("/api/projects", signal)),
});

/** A project one can join something to, as dialogs offer it. */
export type Choice = Pick<Project, "key" | "name" | "colour" | "icon" | "chats" | "records">;

/**
 * The projects to offer: those the service knows, and those only chats name
 * (a repository nobody named), each once, by name. Folders nobody gathered
 * into a project are not offered.
 */
export function projectChoices(
  listed: readonly Project[],
  groups: readonly Pick<Group, "key" | "name" | "chats">[],
  leave: readonly string[] = [],
): Choice[] {
  const byKey = new Map<string, Choice>();
  for (const project of listed)
    if (!unassigned(project.key, project)) byKey.set(project.key, project);
  for (const group of groups)
    if (!byKey.has(group.key) && !unassigned(group.key, undefined))
      byKey.set(group.key, {
        key: group.key,
        name: group.name,
        colour: null,
        icon: null,
        chats: group.chats.length,
        records: 0,
      });
  return [...byKey.values()]
    .filter((choice) => !leave.includes(choice.key))
    .sort((a, b) => a.name.localeCompare(b.name));
}

/** The palette place of a project's colour, for its tile. */
export function colourTint(colour: Colour | null | undefined): PaletteTint | null {
  const place = colour ? Number(colour.slice("chart-".length)) : Number.NaN;
  return place >= 1 && place <= 8 ? (place as PaletteTint) : null;
}

/** A folder key's machine and path; nothing for a repository address. */
export function folderOf(key: string): { readonly machine: string; readonly path: string } | null {
  const at = key.indexOf(":");
  if (at <= 0) return null;
  const machine = key.slice(0, at);
  const path = key.slice(at + 1);
  if (machine.includes("/") || path.startsWith("//")) return null;
  return /^(\/|[a-z]:\/)/i.test(path) ? { machine, path } : null;
}

/** The identifier a project's key stands for. */
export function identifierOf(key: string): Identifier {
  const folder = folderOf(key);
  return folder
    ? { kind: "folder", node_id: folder.machine, path: folder.path }
    : { kind: "repository", address: key };
}

/** The key an identifier names, as project keys are written. */
export function keyOf(identifier: Identifier): string {
  return identifier.kind === "folder"
    ? `${identifier.node_id}:${identifier.path}`
    : identifier.address;
}

/** The memory scope a project's key names: its address or its folder. */
export function scopeOf(key: string): Scope {
  const folder = folderOf(key);
  return folder
    ? { kind: "local_project", path: folder.path }
    : { kind: "repository", identity: key };
}

/** The last part of a path or an address. */
export function lastPart(value: string): string {
  return value.split(/[\\/]/).filter(Boolean).at(-1) ?? value;
}

/**
 * A folder nobody gathered into a project: its key is a folder, and it has
 * no name, colour, icon or alias of the person's. Its chats stay searchable;
 * the Projects page offers it as one quiet line with "Add to a project".
 */
export function unassigned(key: string, project: Project | undefined): boolean {
  const folder = folderOf(key);
  if (!folder) return false;
  return (
    !project ||
    (project.aliases.length === 0 &&
      project.colour === null &&
      project.icon === null &&
      project.name === lastPart(folder.path))
  );
}

/** One row of "Also known as". */
interface Known {
  readonly label: string;
  /** Under the label: when it was current, and how many chats. */
  readonly detail: string;
  readonly how: "found" | "added";
  /** An alias row, which Detach removes; a folder seen in chats has none. */
  readonly alias?: Identifier;
}
export interface KnownGroup {
  readonly title: string;
  readonly rows: readonly Known[];
}

const plural = (count: number, word: string) =>
  `${count.toLocaleString()} ${word}${count === 1 ? "" : "s"}`;
const parentOf = (path: string) => path.replace(/[\\/][^\\/]+[\\/]?$/, "") || "/";

/**
 * What a project is known by: its repository addresses, then its folders on
 * each machine. Folders come from the alias rows and from the folders its
 * chats ran in; several folders beside one another (worktrees) read as one
 * row with their count.
 */
export function knownBy(key: string, project: Project | undefined, group?: Group): KnownGroup[] {
  const aliases = project?.aliases ?? [];
  const addresses: Known[] = [];
  if (!folderOf(key)) addresses.push({ label: key, detail: "Current address", how: "found" });
  for (const alias of aliases) {
    if (alias.identifier.kind !== "repository") continue;
    addresses.push({
      label: alias.identifier.address,
      detail: alias.source === "detected" ? "Earlier address" : "Joined to this project",
      how: alias.source === "detected" ? "found" : "added",
      alias: alias.identifier,
    });
  }
  const machines = new Map<string, Known[]>();
  const add = (machine: string, row: Known) =>
    machines.set(machine, [...(machines.get(machine) ?? []), row]);
  const own = folderOf(key);
  if (own) add(own.machine, { label: own.path, detail: "This project’s folder", how: "found" });
  for (const alias of aliases) {
    if (alias.identifier.kind !== "folder") continue;
    add(alias.identifier.node_id, {
      label: alias.identifier.path,
      detail: alias.source === "detected" ? "Joined by Mash" : "Joined to this project",
      how: alias.source === "detected" ? "found" : "added",
      alias: alias.identifier,
    });
  }
  const listed = new Set(
    [...machines].flatMap(([machine, rows]) => rows.map((row) => `${machine}:${row.label}`)),
  );
  const seen = new Map<string, Map<string, number>>();
  for (const chat of group?.chats ?? []) {
    if (!chat.project || listed.has(`${chat.machine}:${chat.project}`)) continue;
    const folders = seen.get(chat.machine) ?? new Map<string, number>();
    folders.set(chat.project, (folders.get(chat.project) ?? 0) + 1);
    seen.set(chat.machine, folders);
  }
  const word = folderOf(key) ? "folder" : "worktree";
  for (const [machine, folders] of [...seen].sort((a, b) => a[0].localeCompare(b[0]))) {
    const parents = new Map<string, [string, number][]>();
    for (const entry of folders) {
      const parent = parentOf(entry[0]);
      parents.set(parent, [...(parents.get(parent) ?? []), entry]);
    }
    const rows: Known[] = [];
    for (const [parent, entries] of parents) {
      const chats = entries.reduce((sum, [, count]) => sum + count, 0);
      rows.push(
        entries.length > 1
          ? {
              label: `${plural(entries.length, word)} under ${parent}`,
              detail: plural(chats, "chat"),
              how: "found",
            }
          : { label: entries[0]?.[0] ?? parent, detail: plural(chats, "chat"), how: "found" },
      );
    }
    for (const row of rows.sort((a, b) => a.label.localeCompare(b.label))) add(machine, row);
  }
  return [
    ...(addresses.length ? [{ title: "Repository addresses", rows: addresses }] : []),
    ...[...machines].map(([machine, rows]) => ({ title: `Folders on ${machine}`, rows })),
  ];
}

/** A change Mash did not take. `stale` means the page was out of date. */
export class ProjectRefused extends Error {
  constructor(
    message: string,
    readonly stale: boolean,
  ) {
    super(message);
    this.name = "ProjectRefused";
  }
}

export type Edit = Sent<"/api/projects/change">;
export type Moved = Wire["RecordMoved"];

/** Sends one change or move, once. A refused or unanswered one is reported,
 * never sent again by itself. */
export async function sendEdit(edit: Edit): Promise<Wire["ProjectEdited"]> {
  const response = await send("/api/projects/change", {
    method: "POST",
    cache: "no-store",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(edit),
    signal: AbortSignal.timeout(45_000),
  }).catch(() => {
    throw new ProjectRefused("Mash did not answer. Reload to see whether it changed.", false);
  });
  if (response.ok) return (await response.json()) as Wire["ProjectEdited"];
  if (response.status === 401) void check();
  let detail = "";
  try {
    detail = ((await response.json()) as Wire["Failure"]).error.message;
  } catch {
    /* A failure without a reason keeps the plain line. */
  }
  throw new ProjectRefused(
    response.status === 409
      ? `${detail || "The projects changed."} Reload and try again.`
      : detail || "Mash did not take the change.",
    response.status === 409,
  );
}

/** What a move preview says, such as "2 decisions and 1 preference". */
export function moveSummary(moved: Moved): string {
  const parts = [
    [moved.decisions, "decision"],
    [moved.preferences, "preference"],
    [moved.notes, "note"],
  ] as const;
  const named = parts.filter(([count]) => count > 0).map(([count, word]) => plural(count, word));
  if (!named.length) return "No memory";
  return named.length === 1
    ? (named[0] ?? "")
    : `${named.slice(0, -1).join(", ")} and ${named.at(-1)}`;
}
