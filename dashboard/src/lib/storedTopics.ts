import { type HistorySelection, parseHistorySelection } from "./insightScope";
import { insightRequest, list, object, text } from "./insights";

export interface StoredTopic {
  readonly id: string;
  readonly level: number;
  readonly parent_id: string | null;
  readonly title: string | null;
  readonly description: string | null;
  readonly chats: number;
  readonly turns: number;
  readonly centroid: readonly number[];
}
export interface StoredTopicMember {
  readonly node: string;
  readonly source_id: string;
  readonly chat_id: string;
  readonly turn_id: string;
  readonly message_ids: readonly string[];
  readonly topic_id: string | null;
  readonly title: string;
  readonly timestamp: number | null;
}
export interface StoredTopics {
  readonly kind: "stored_topics";
  readonly format_version: 1;
  readonly source_revision: string;
  readonly scope: HistorySelection | null;
  readonly methods: {
    readonly grouping: string | null;
    readonly preparation: string | null;
    readonly keywords: string | null;
    readonly embedding: string | null;
  };
  readonly generation: number;
  readonly recipe: string | null;
  readonly freshness: "current" | "stale" | "missing";
  readonly embeddings:
    | { readonly state: "installed" }
    | { readonly state: "unavailable"; readonly message: string };
  readonly sources: readonly { readonly id: string; readonly node: string }[];
  readonly topics: readonly StoredTopic[];
  readonly members: readonly StoredTopicMember[];
  readonly coverage: {
    readonly selected_turns: number;
    readonly processed_turns: number;
    readonly classified_turns: number;
    readonly outlier_turns: number;
  };
  readonly warnings: readonly string[];
}

function count(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0)
    throw new Error("Mash returned an invalid stored-topic count.");
  return value;
}
function optionalText(value: unknown): string | null {
  return value === null ? null : text(value);
}
function timestamp(value: unknown): number | null {
  if (value === null) return null;
  if (typeof value !== "number" || !Number.isSafeInteger(value))
    throw new Error("Mash returned an invalid stored-topic date.");
  return value;
}
function topic(value: unknown): StoredTopic {
  const row = object(value);
  const centroid = list(row.centroid).map((value) => {
    if (typeof value !== "number" || !Number.isFinite(value))
      throw new Error("Mash returned an invalid selected topic centroid.");
    return value;
  });
  if (!centroid.length || centroid.length > 4096 || !centroid.some((value) => value !== 0))
    throw new Error("Mash returned an unusable selected topic centroid.");
  const level = count(row.level);
  if (level > 2) throw new Error("Mash returned an unsupported topic hierarchy.");
  return {
    id: text(row.id),
    level,
    parent_id: optionalText(row.parent_id),
    title: optionalText(row.title),
    description: optionalText(row.description),
    chats: count(row.chats),
    turns: count(row.turns),
    centroid,
  };
}
function member(value: unknown): StoredTopicMember {
  const row = object(value);
  const message_ids = list(row.message_ids).map(text);
  if (!message_ids.length) throw new Error("Mash returned topic evidence without messages.");
  return {
    node: text(row.node),
    source_id: text(row.source_id),
    chat_id: text(row.chat_id),
    turn_id: text(row.turn_id),
    message_ids,
    topic_id: optionalText(row.topic_id),
    title: text(row.title),
    timestamp: timestamp(row.timestamp),
  };
}
export function parseStoredTopics(value: unknown): StoredTopics {
  const row = object(value);
  if (row.kind !== "stored_topics" || row.format_version !== 1)
    throw new Error("This stored-topic result requires a newer dashboard.");
  const freshness = row.freshness;
  if (freshness !== "current" && freshness !== "stale" && freshness !== "missing")
    throw new Error("Mash returned an invalid topic freshness state.");
  const available = object(row.embeddings);
  if (available.state !== "installed" && available.state !== "unavailable")
    throw new Error("Mash returned an invalid local model state.");
  const coverage = object(row.coverage);
  const methods = object(row.methods);
  const topics = list(row.topics).map(topic);
  const members = list(row.members).map(member);
  if (topics.length > 5000 || members.length > 20000)
    throw new Error("Mash returned too much stored topic evidence.");
  const byId = new Map(topics.map((topic) => [topic.id, topic]));
  if (byId.size !== topics.length) throw new Error("Mash returned duplicate topic IDs.");
  if (
    new Set(
      members.map((member) => JSON.stringify([member.source_id, member.chat_id, member.turn_id])),
    ).size !== members.length
  )
    throw new Error("Mash returned duplicate stored topic members.");
  for (const topic of topics) {
    const parent = topic.parent_id === null ? null : byId.get(topic.parent_id);
    if (topic.parent_id !== null && (!parent || parent.level <= topic.level))
      throw new Error("Mash returned an inconsistent topic hierarchy.");
    if (topic.centroid.length !== topics[0]?.centroid.length)
      throw new Error("Mash returned incompatible selected centroids.");
  }
  if (members.some((member) => member.topic_id !== null && byId.get(member.topic_id)?.level !== 0))
    throw new Error("Mash returned a member outside its stored hierarchy.");
  const processed = count(coverage.processed_turns);
  const classified = count(coverage.classified_turns);
  const outliers = count(coverage.outlier_turns);
  const selected = count(coverage.selected_turns);
  if (
    processed !== members.length ||
    classified + outliers !== processed ||
    processed > selected ||
    members.filter((member) => member.topic_id !== null).length !== classified
  )
    throw new Error("Mash returned inconsistent stored topic coverage.");
  return {
    kind: "stored_topics",
    format_version: 1,
    source_revision: text(row.source_revision),
    generation: count(row.generation),
    scope: parseHistorySelection(row.scope),
    methods: {
      grouping: optionalText(methods.grouping),
      preparation: optionalText(methods.preparation),
      keywords: optionalText(methods.keywords),
      embedding: optionalText(methods.embedding),
    },
    recipe: optionalText(row.recipe),
    freshness,
    embeddings:
      available.state === "installed"
        ? { state: "installed" }
        : { state: "unavailable", message: text(available.message) },
    sources: list(row.sources).map((value) => {
      const source = object(value);
      return { id: text(source.id), node: text(source.node) };
    }),
    topics,
    members,
    coverage: {
      selected_turns: selected,
      processed_turns: processed,
      classified_turns: classified,
      outlier_turns: outliers,
    },
    warnings: list(row.warnings).map(text),
  };
}
export async function readStoredTopics(
  selection: HistorySelection,
  signal: AbortSignal,
): Promise<StoredTopics> {
  return parseStoredTopics(await insightRequest("topics", signal, { selection }));
}
/** Ancestor membership is a union of the same selected canonical base members. */
export function topicMembers(result: StoredTopics, id: string): readonly StoredTopicMember[] {
  const parents = new Map(result.topics.map((topic) => [topic.id, topic.parent_id]));
  return result.members.filter((member) => {
    let current = member.topic_id;
    for (let depth = 0; current !== null && depth < 3; depth += 1) {
      if (current === id) return true;
      current = parents.get(current) ?? null;
    }
    return false;
  });
}
