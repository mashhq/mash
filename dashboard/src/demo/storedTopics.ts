// Made-up stored membership. Selections filter these IDs; they never fit them.
import { parseHistorySelection } from "../lib/insightScope";
import { object } from "../lib/insights";
import type { StoredTopicMember, StoredTopics } from "../lib/storedTopics";
import { chats } from "./history";

const DAY = 86_400_000;
const projects = [...new Set(chats.map((chat) => chat.project))].sort();
const groups = projects.map((project, index) => ({
  project,
  id: (index + 1).toString(16).padStart(16, "0"),
  centroid: projects.map((_, at) => (at === index ? 1 : 0)),
}));

export function storedTopicFixture(body: unknown, now: number): StoredTopics {
  const selection = parseHistorySelection(object(body).selection) ?? {};
  const members: StoredTopicMember[] = [];
  for (const chat of chats) {
    const source_id = `demo-${chat.machine}`;
    const timestamp = Math.round(now - chat.daysAgo * DAY);
    if (selection.start != null && timestamp < selection.start) continue;
    if (selection.end != null && timestamp >= selection.end) continue;
    if (selection.projects && !selection.projects.includes(chat.project)) continue;
    if (selection.sources && !selection.sources.includes(source_id)) continue;
    if (selection.agents && !selection.agents.some((agent) => agent === chat.agent)) continue;
    if (
      selection.chats &&
      !selection.chats.some((ref) => ref.source_id === source_id && ref.chat_id === chat.id)
    )
      continue;
    const group = groups.find((group) => group.project === chat.project);
    if (!group || (selection.topics && !selection.topics.includes(group.id))) continue;
    members.push({
      node: chat.machine,
      source_id,
      chat_id: chat.id,
      turn_id: `${chat.id}-turn`,
      message_ids: [`${chat.id}-0`],
      topic_id: group.id,
      title: chat.title,
      timestamp,
    });
  }
  return {
    kind: "stored_topics",
    format_version: 1,
    scope: selection,
    source_revision: "demo-dialogue-revision-1",
    generation: 1,
    recipe: "demo-stored-dialogue-v1",
    freshness: "current",
    embeddings: { state: "installed" },
    methods: {
      grouping: "demo-fixed-membership",
      preparation: "demo-dialogue",
      keywords: "demo-scoped-project-labels",
      embedding: "demo-unit-basis",
    },
    sources: [...new Set(chats.map((chat) => chat.machine))]
      .sort()
      .map((node) => ({ id: `demo-${node}`, node })),
    topics: groups.flatMap((group) => {
      const selected = members.filter((member) => member.topic_id === group.id);
      return selected.length
        ? [
            {
              id: group.id,
              level: 0,
              parent_id: null,
              title: selected[0]?.title ?? null,
              description: "Selected demo dialogue.",
              chats: selected.length,
              turns: selected.length,
              centroid: group.centroid,
            },
          ]
        : [];
    }),
    members,
    coverage: {
      selected_turns: members.length,
      processed_turns: members.length,
      classified_turns: members.length,
      outlier_turns: 0,
    },
    warnings: [],
  };
}
