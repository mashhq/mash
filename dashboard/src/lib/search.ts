import { isAgent } from "./api";
import type { Wire } from "./routes";
import type { Agent, SearchFilters } from "./types";

export const dateRanges = [
  { days: null, label: "any time" },
  { days: 1, label: "today" },
  { days: 7, label: "past week" },
  { days: 31, label: "past month" },
] as const;
export const sorts = [
  { value: "new", label: "newest" },
  { value: "old", label: "oldest" },
] as const;
export type Sort = (typeof sorts)[number]["value"];
/** How results for a query are ordered: newest sorts each page of the best matches. */
export const rankings = [
  { value: "relevance", label: "best match" },
  { value: "recent", label: "newest" },
] as const;
type Ranking = (typeof rankings)[number]["value"];

export const searchIntents = [
  { value: "default", label: "default" },
  { value: "exact-mention", label: "words" },
  { value: "related-discussion", label: "meaning" },
] as const satisfies readonly { value: "default" | Wire["Intent"]; label: string }[];
export type SearchIntent = (typeof searchIntents)[number]["value"];

export function parseIntent(value: string | null): SearchIntent {
  return searchIntents.find((intent) => intent.value === value)?.value ?? "default";
}

/** What a query's results show: chats and saved memory, or one of them. */
export const shows = [
  { value: "all", label: "All" },
  { value: "chats", label: "Chats" },
  { value: "memory", label: "Memory" },
] as const;
type Show = (typeof shows)[number]["value"];

/**
 * A search as the address bar states it. Results are read from this, so the
 * controls on the page stay drafts until they are applied.
 */
export interface Applied {
  readonly query: string;
  readonly intent: SearchIntent;
  readonly agents: readonly Agent[];
  readonly machines: readonly string[];
  readonly projects: readonly string[];
  readonly days: number | null;
  /** Order for a chat list without a query. */
  readonly sort: Sort;
  /** Order for a query's results. */
  readonly rank: Ranking;
  /** Zero-based position of the first result shown. */
  readonly offset: number;
  /** Whether a chat list shows subagent chats as rows of their own. */
  readonly subagents: "folded" | "shown";
  /** Whether a query's results include matches in subagent chats. */
  readonly subagentHits: "included" | "hidden";
  /** Which of a query's results are shown; it never changes what was searched. */
  readonly show: Show;
}

export const subagentViews = [
  { value: "folded", label: "Fold into their parent chat" },
  { value: "shown", label: "Show in the list too" },
] as const;

export const subagentHitViews = [
  { value: "hidden", label: "Leave subagent chats out" },
  { value: "included", label: "Include matches in subagent chats" },
] as const;

function list(params: URLSearchParams, name: string): string[] {
  return (params.get(name) ?? "").split(",").filter(Boolean);
}

export function parseApplied(params: string): Applied {
  const values = new URLSearchParams(params);
  const query = (values.get("q") ?? "").trim();
  const days = Number(values.get("days"));
  const offset = Number(values.get("offset"));
  return {
    query,
    intent: query ? parseIntent(values.get("intent")) : "default",
    agents: list(values, "agent").filter(isAgent),
    machines: list(values, "machine"),
    projects: list(values, "project"),
    days: dateRanges.some((range) => range.days === days) && days > 0 ? days : null,
    sort: values.get("sort") === "old" ? "old" : "new",
    rank: values.get("rank") === "recent" ? "recent" : "relevance",
    offset: Number.isSafeInteger(offset) && offset > 0 ? offset : 0,
    subagents: values.get("subagents") === "shown" ? "shown" : "folded",
    subagentHits: values.get("subagent_hits") === "included" ? "included" : "hidden",
    show: (query && shows.find((show) => show.value === values.get("show"))?.value) || "all",
  };
}

/** `base` is the page the search belongs to: the chat list, or the export page. */
export function appliedHref(applied: Applied, base = "#/search"): string {
  const params = new URLSearchParams();
  if (applied.query) {
    params.set("q", applied.query);
    if (applied.intent !== "default") params.set("intent", applied.intent);
  }
  if (applied.agents.length) params.set("agent", applied.agents.join(","));
  if (applied.machines.length) params.set("machine", applied.machines.join(","));
  if (applied.projects.length) params.set("project", applied.projects.join(","));
  if (applied.days !== null) params.set("days", String(applied.days));
  if (applied.sort !== "new") params.set("sort", applied.sort);
  if (applied.rank !== "relevance") params.set("rank", applied.rank);
  if (applied.offset) params.set("offset", String(applied.offset));
  if (applied.subagents === "shown") params.set("subagents", "shown");
  if (applied.query && applied.subagentHits === "included") params.set("subagent_hits", "included");
  if (applied.query && applied.show !== "all") params.set("show", applied.show);
  return params.size ? `${base}?${params}` : base;
}

export function filtersOf(applied: Applied): SearchFilters {
  return {
    agents: applied.agents,
    machines: applied.machines,
    projects: applied.projects,
    days: applied.days,
  };
}

/** Whether two searches would return the same results, ignoring the page. */
export function sameSearch(a: Applied, b: Applied): boolean {
  return searchedHref(a) === searchedHref(b);
}

/** A search's address without its page or which results are shown: what was
 * asked. Results are kept under it, so changing either rereads nothing. */
function searchedHref(applied: Applied): string {
  return appliedHref({ ...applied, offset: 0, show: "all" });
}

/** The parameters of a query's page of chats, whichever results are shown. */
export function chatsParams(params: string): string {
  const values = new URLSearchParams(params);
  values.delete("show");
  return values.toString();
}
