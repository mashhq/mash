// The chats behind a mark on "Your month": a topic's or an area's chats, a
// repository's, or those whose prompts fell in one hour of the week. The
// first three are in the reflection's context already; an hour's are one
// read-only Insights query, like the heatmap they are picked from.
import type { InsightQuery, InsightResult } from "./insights";
import { type AreaTag, type ChatRef, findChat, type ReflectionContext } from "./reflection";
import type { MonthSources } from "./reflectionCharts";
import type { Period } from "./reflectionPeriod";

/** One chat in a sheet: where it opens, what it is called and a word on why it is listed. */
export interface SheetChat {
  readonly id: string;
  readonly node: string;
  readonly title: string;
  readonly agent: string;
  readonly detail: string;
}

/** What a sheet of chats shows: what was picked, and its chats, or null while they are read. */
export interface ChatsSheet {
  readonly title: string;
  readonly lede: string;
  readonly chats: readonly SheetChat[] | null;
}

const plural = (count: number, one: string): string => `${count} ${one}${count === 1 ? "" : "s"}`;

function sheetChat(chat: ReflectionContext["chats"][number]): SheetChat {
  return {
    id: chat.ref.chat_id,
    node: chat.machine,
    title: chat.title || chat.first_prompt || "Untitled chat",
    agent: chat.agent,
    detail: [chat.repository, plural(chat.prompts, "prompt")].filter(Boolean).join(" · "),
  };
}

/** The context's chats the references name, busiest first; a reference it lacks is left out. */
export function contextChats(
  context: ReflectionContext,
  refs: readonly ChatRef[],
): readonly SheetChat[] {
  return refs
    .flatMap((ref) => findChat(context, ref) ?? [])
    .sort((left, right) => right.prompts - left.prompts)
    .map(sheetChat);
}

/** The month's chats in one repository, busiest first. */
export function repositoryChats(
  context: ReflectionContext,
  repository: string,
): readonly SheetChat[] {
  return contextChats(
    context,
    context.chats.filter((chat) => chat.repository === repository).map((chat) => chat.ref),
  );
}

/** An area's chats: of the whole month, or of one project when `project` names one. */
export function areaChats(
  context: ReflectionContext,
  tag: AreaTag,
  project: string | null,
): readonly SheetChat[] {
  const refs =
    project === null
      ? tag.chats
      : tag.chats.filter((ref) => findChat(context, ref)?.repository === project);
  return contextChats(context, refs);
}

const dayNames = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/** An hour of the week as the page says it: "Tuesday 4 PM". `weekday` is 1 for Monday. */
export function hourName(weekday: number, hour: number): string {
  return `${dayNames[weekday - 1] ?? ""} ${hour % 12 || 12} ${hour < 12 ? "AM" : "PM"}`;
}

/**
 * The chats with prompts the person typed in one hour of the week (Monday is
 * 1), in the period's time zone, as the heatmap counts them: the most such
 * prompts first, at most fifty.
 */
export function hourChatsQuery(
  period: Period,
  sources: MonthSources,
  weekday: number,
  hour: number,
): InsightQuery {
  const local = "timezone($tz, m.created_at)";
  return {
    ...(sources ? { nodes: [...new Set(sources.map((source) => source.node))] } : {}),
    selection: { start: Date.parse(period.start), end: Date.parse(period.end) },
    sql: `SELECT c.id AS chat_id, c.node AS node_id, c.title, c.agent, count(*) AS hour_prompts\nFROM messages m\nJOIN chats c ON c.source_id = m.source_id AND c.id = m.chat_id\nWHERE m.role = 'user' AND m.has_dialogue AND m.origin = 'person'\n  AND m.created_at IS NOT NULL\n  AND extract(isodow FROM ${local}) = $weekday\n  AND extract(hour FROM ${local}) = $hour\nGROUP BY 1, 2, 3, 4\nORDER BY hour_prompts DESC, max(m.created_at) DESC\nLIMIT 50`,
    parameters: { tz: period.timeZone, weekday, hour },
  };
}

/** The chats an hour's query found, each with its prompts in that hour. */
export function hourChats(result: InsightResult): readonly SheetChat[] {
  const column = (name: string) => result.columns.findIndex((item) => item.name === name);
  const [id, node, title, agent, prompts] = [
    "chat_id",
    "node_id",
    "title",
    "agent",
    "hour_prompts",
  ].map(column);
  return result.rows.flatMap((row) => {
    const [chat, machine, name, by, count] = [id, node, title, agent, prompts].map(
      (index) => row[index ?? -1],
    );
    return typeof chat === "string" && typeof machine === "string"
      ? [
          {
            id: chat,
            node: machine,
            title: typeof name === "string" && name ? name : "Untitled chat",
            agent: typeof by === "string" ? by : "",
            detail: typeof count === "number" ? `${plural(count, "prompt")} that hour` : "",
          },
        ]
      : [];
  });
}
