// The reader's choices about projects: pinned ones come first wherever
// projects are listed, and hidden ones are left out of those lists. Their
// chats stay in search and in every chat list. The choices are kept by the
// dashboard, beside its index, so they follow the reader between browsers;
// see crates/mash-dash's project_choices.rs.
import { createQuery, queryOptions, useQueryClient } from "@tanstack/svelte-query";
import { stableRead } from "./queries";
import type { Answer } from "./routes";
import { get, post } from "./services.svelte";

type Choices = Answer<"/api/projects/choices">;

const projectChoicesOptions = queryOptions({
  ...stableRead,
  queryKey: ["project-choices"],
  queryFn: ({ signal }) => get("/api/projects/choices", signal),
});

/**
 * A project as a choice names it: its key, with the folders its chats ran in.
 * A choice made before chats were grouped by project names a folder, and
 * still holds for the project that folder's chats belong to.
 */
type Chosen =
  | string
  | { readonly key: string; readonly folders?: readonly (readonly [string, number])[] };

/** Whether a list of choices names `project`. */
export function names(list: readonly string[], project: Chosen): boolean {
  if (typeof project === "string") return list.includes(project);
  return (
    list.includes(project.key) ||
    (project.folders ?? []).some(([folder]) => folder !== "" && list.includes(folder))
  );
}

/** `projects` with the pinned ones first, in the order they were pinned,
 * then the rest in their own order. A pin with no chats in view is left out. */
export function pinnedFirst<T extends Exclude<Chosen, string>>(
  projects: readonly T[],
  pinned: readonly string[],
): T[] {
  const first: T[] = [];
  for (const pin of pinned) {
    const found = projects.find((project) => names([pin], project));
    if (found && !first.includes(found)) first.push(found);
  }
  const rest = projects.filter((project) => !first.includes(project));
  return [...first, ...rest];
}

/** `projects` without the hidden ones. */
export function withoutHidden<T extends Exclude<Chosen, string>>(
  projects: readonly T[],
  hidden: readonly string[],
): T[] {
  return projects.filter((project) => !names(hidden, project));
}

/** The sidebar's short list: every pinned project, then the most recent
 * others that are not hidden, while there is room for `room` in all. */
export function sidebarProjects<T extends Exclude<Chosen, string>>(
  recent: readonly T[],
  choices: { readonly pinned: readonly string[]; readonly hidden: readonly string[] },
  room: number,
): T[] {
  const ordered = pinnedFirst(withoutHidden(recent, choices.hidden), choices.pinned);
  const pinnedShown = ordered.filter((project) => names(choices.pinned, project)).length;
  return ordered.slice(0, Math.max(room, pinnedShown));
}

/** The choices, and pinning or hiding a project. A project is pinned or hidden,
 * never both: hiding unpins it and pinning shows it again. The lists change on
 * screen at once and go back if the dashboard refuses the change. */
export function createProjectChoices() {
  const client = useQueryClient();
  const choices = createQuery(() => projectChoicesOptions);
  const pinned = (): readonly string[] => choices.data?.pinned ?? [];
  const hidden = (): readonly string[] => choices.data?.hidden ?? [];
  async function save(next: { pinned: string[]; hidden: string[] }): Promise<void> {
    const before = choices.data;
    client.setQueryData<Choices>(["project-choices"], { ...next, editable: true });
    try {
      client.setQueryData<Choices>(["project-choices"], await post("/api/projects/choices", next));
    } catch {
      client.setQueryData<Choices | undefined>(["project-choices"], before);
    }
  }
  // Dropping a choice drops whatever named the project, its key or a folder.
  const without = (list: readonly string[], project: Chosen) =>
    list.filter((key) => !names([key], project));
  const key = (project: Chosen) => (typeof project === "string" ? project : project.key);
  return {
    get pinned(): readonly string[] {
      return pinned();
    },
    get hidden(): readonly string[] {
      return hidden();
    },
    /** Whether this dashboard accepts a change to the choices. */
    get editable(): boolean {
      return choices.data?.editable ?? false;
    },
    isPinned: (project: Chosen): boolean => names(pinned(), project),
    isHidden: (project: Chosen): boolean => names(hidden(), project),
    togglePin(project: Chosen): Promise<void> {
      return save(
        names(pinned(), project)
          ? { pinned: without(pinned(), project), hidden: [...hidden()] }
          : { pinned: [...pinned(), key(project)], hidden: without(hidden(), project) },
      );
    },
    toggleHidden(project: Chosen): Promise<void> {
      return save(
        names(hidden(), project)
          ? { pinned: [...pinned()], hidden: without(hidden(), project) }
          : { pinned: without(pinned(), project), hidden: [...hidden(), key(project)] },
      );
    },
  };
}
