import { isAgent } from "./api";
import { list, object, text } from "./insights";
import type { Agent } from "./types";

interface ChatRef {
  readonly source_id: string;
  readonly chat_id: string;
}
export interface HistorySelection {
  readonly chats?: readonly ChatRef[] | null;
  readonly turns?: readonly (ChatRef & { readonly turn_id: string })[] | null;
  readonly start?: number | null;
  readonly end?: number | null;
  readonly projects?: readonly string[] | null;
  readonly agents?: readonly Agent[] | null;
  readonly exporters?: readonly string[] | null;
  readonly sources?: readonly string[] | null;
  readonly exclude_subagents?: boolean;
  readonly topics?: readonly string[] | null;
  readonly subjects?: readonly string[] | null;
}

function epoch(value: unknown): number | null {
  if (value === null) return null;
  if (typeof value !== "number" || !Number.isSafeInteger(value))
    throw new Error("Mash returned an invalid history timestamp.");
  return value;
}
function reference(value: unknown): ChatRef {
  const row = object(value);
  return { source_id: text(row.source_id), chat_id: text(row.chat_id) };
}
function agent(value: unknown): Agent {
  const name = text(value);
  if (!isAgent(name)) throw new Error("Mash returned an unsupported history agent.");
  return name;
}

export function parseHistorySelection(value: unknown): HistorySelection | null {
  if (value == null) return null;
  const row = object(value);
  const fields = [
    "chats",
    "turns",
    "start",
    "end",
    "projects",
    "agents",
    "exporters",
    "sources",
    "exclude_subagents",
    "topics",
    "subjects",
  ];
  if (Object.keys(row).some((key) => !fields.includes(key)))
    throw new Error("This history selection requires a newer dashboard.");
  if (row.chats != null && row.turns != null)
    throw new Error("Mash returned both chat and turn history selections.");
  if (row.exclude_subagents !== undefined && typeof row.exclude_subagents !== "boolean")
    throw new Error("Mash returned an invalid subagent selection.");
  const scope: HistorySelection = {
    ...(row.topics === undefined
      ? {}
      : { topics: row.topics === null ? null : list(row.topics).map(text) }),
    ...(row.subjects === undefined
      ? {}
      : { subjects: row.subjects === null ? null : list(row.subjects).map(text) }),
    ...(row.chats === undefined
      ? {}
      : { chats: row.chats === null ? null : list(row.chats).map(reference) }),
    ...(row.turns === undefined
      ? {}
      : {
          turns:
            row.turns === null
              ? null
              : list(row.turns).map((value) => ({
                  ...reference(value),
                  turn_id: text(object(value).turn_id),
                })),
        }),
    ...(row.start === undefined ? {} : { start: epoch(row.start) }),
    ...(row.end === undefined ? {} : { end: epoch(row.end) }),
    ...(row.projects === undefined
      ? {}
      : { projects: row.projects === null ? null : list(row.projects).map(text) }),
    ...(row.agents === undefined
      ? {}
      : { agents: row.agents === null ? null : list(row.agents).map(agent) }),
    ...(row.sources === undefined
      ? {}
      : { sources: row.sources === null ? null : list(row.sources).map(text) }),
    ...(row.exporters === undefined
      ? {}
      : { exporters: row.exporters === null ? null : list(row.exporters).map(text) }),
    ...(row.exclude_subagents === undefined ? {} : { exclude_subagents: row.exclude_subagents }),
  };
  if (scope.start != null && scope.end != null && scope.start >= scope.end)
    throw new Error("Mash returned an invalid history date range.");
  return scope;
}
