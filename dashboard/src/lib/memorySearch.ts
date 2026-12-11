import { highlightParts } from "./highlight";
import { stableRead } from "./queries";
import {
  type Evidence,
  type Field,
  type NativeRecord,
  type Revision,
  recordPage,
  scopedRecordPage,
} from "./records";
import { type Scope, scopeText } from "./scope.svelte";

// Saved memory on the search page: the memories a query finds, ranked by the
// service, and the memories saved from the chats a page of results lists.

const names: Readonly<Record<Field, string>> = {
  statement: "the statement",
  rationale: "the reason",
  quote: "a quoted message",
};

/** Why a memory was found, as a line: "Matched in the statement and the
 * reason". Empty when the service did not say. */
export function why(matched: readonly Field[]): string {
  const parts = matched.map((field) => names[field]);
  const last = parts.pop();
  if (last === undefined) return "";
  return `Matched in ${parts.length ? `${parts.join(", ")} and ${last}` : last}`;
}

/** A memory's revision in force. */
export function current(record: NativeRecord): Revision | undefined {
  return record.revisions.find((revision) => revision.revision === record.currentRevision);
}

/** The quote shown under a found memory: the one holding the query's words
 * when a quote matched, else the first it cites. */
export function shownQuote(
  revision: Revision,
  matched: readonly Field[],
  query: string,
): Evidence | undefined {
  const holds = (source: Evidence) => highlightParts(source.quote, query).some((part) => part.hit);
  return (
    (matched.includes("quote") ? revision.evidence.find(holds) : undefined) ?? revision.evidence[0]
  );
}

/** Names a chat on its machine. */
export function chatKey(node: string, chat: string): string {
  return JSON.stringify([node, chat]);
}

/** The memories in force that cite each chat, by `chatKey`. A memory that was
 * replaced or taken back no longer says what its chat settled. */
export function savedByChat(
  records: readonly NativeRecord[],
): ReadonlyMap<string, readonly NativeRecord[]> {
  const saved = new Map<string, NativeRecord[]>();
  for (const record of records) {
    const revision = current(record);
    const state = revision?.details.state;
    if (!revision || state === "superseded" || state === "withdrawn") continue;
    for (const chat of new Set(revision.evidence.map((source) => source.chatId))) {
      const key = chatKey(record.node, chat);
      saved.set(key, [...(saved.get(key) ?? []), record]);
    }
  }
  return saved;
}

/** The memories a query finds, best match first, in the scope being viewed. */
export function rankedMemory(query: string, scope: Scope | undefined) {
  return {
    ...stableRead,
    queryKey: ["search-memory", query, scope ? scopeText(scope) : ""] as const,
    enabled: !!query && scope !== undefined,
    queryFn: async ({ signal }: { signal: AbortSignal }) => {
      if (!scope) return [];
      const params = new URLSearchParams({ q: query, ranked: "true" });
      return (await scopedRecordPage(params.toString(), scope, signal)).page.records;
    },
  };
}

/** The memories citing any of a results page's chats, in one read. A chat ID
 * holding a comma cannot be listed, and the service takes fifty. */
export function savedFrom(chats: readonly string[]) {
  const listed = [...new Set(chats.filter((chat) => chat && !chat.includes(",")))]
    .sort()
    .slice(0, 50);
  return {
    ...stableRead,
    queryKey: ["search-saved", listed.join(",")] as const,
    enabled: listed.length > 0,
    queryFn: async ({ signal }: { signal: AbortSignal }) =>
      savedByChat(
        (await recordPage(new URLSearchParams({ chats: listed.join(",") }).toString(), signal))
          .records,
      ),
  };
}
