import { describe, expect, it } from "vitest";
import { storedTopicFixture } from "../demo/storedTopics";
import { themeDemo } from "../demo/themes";
import { parseStoredTopics, topicMembers } from "./storedTopics";
import { defaultThemeOptions } from "./themeScope";

const now = Date.UTC(2026, 11, 18);

describe("stored topic reads", () => {
  it("refuses retired demo fits instead of disguising them as stored topics", () => {
    for (const action of ["topics", "clusters"] as const) {
      expect(
        themeDemo("/api/insights/analysis", { request: defaultThemeOptions(action) }, now)?.status,
      ).toBe(400);
    }
    const request = defaultThemeOptions();
    const category = {
      id: "search",
      name: "Search",
      description: "Improving retrieval",
      examples: [],
    };
    expect(
      themeDemo(
        "/api/insights/analysis",
        { request: { ...request, controls: { ...request.controls, categories: [category] } } },
        now,
      )?.status,
    ).toBe(200);
  });
  it("keeps stored IDs when a scope selects fewer real members", () => {
    const full = parseStoredTopics(storedTopicFixture({ selection: {} }, now));
    const member = full.members[0];
    expect(member).toBeDefined();
    if (!member) return;
    const scoped = parseStoredTopics(
      storedTopicFixture(
        { selection: { chats: [{ source_id: member.source_id, chat_id: member.chat_id }] } },
        now,
      ),
    );
    expect(scoped.members).toHaveLength(1);
    expect(scoped.members[0]?.topic_id).toBe(member.topic_id);
    expect(scoped.topics.map((topic) => topic.id)).toEqual([member.topic_id]);
    expect(scoped.coverage).toEqual({
      selected_turns: 1,
      processed_turns: 1,
      classified_turns: 1,
      outlier_turns: 0,
    });
  });

  it("rejects inconsistent coverage, duplicate IDs and invalid vectors", () => {
    const full = storedTopicFixture({ selection: {} }, now);
    expect(() =>
      parseStoredTopics({ ...full, coverage: { ...full.coverage, classified_turns: 0 } }),
    ).toThrow(/coverage/);
    expect(() => parseStoredTopics({ ...full, topics: [...full.topics, full.topics[0]] })).toThrow(
      /duplicate/,
    );
    expect(() =>
      parseStoredTopics({
        ...full,
        topics: full.topics.map((topic) => ({ ...topic, centroid: [Number.NaN] })),
      }),
    ).toThrow(/centroid/);
    expect(() => parseStoredTopics({ ...full, freshness: "building" })).toThrow(/freshness/);
  });

  it("uses ancestor unions without changing canonical base membership", () => {
    const full = storedTopicFixture({ selection: {} }, now);
    const first = full.topics[0];
    if (!first) throw new Error("fixture topics");
    const parent = { ...first, id: "000000000000ffff", level: 1 };
    const result = parseStoredTopics({
      ...full,
      topics: [
        ...full.topics.map((topic) =>
          topic.id === first.id ? { ...topic, parent_id: parent.id } : topic,
        ),
        parent,
      ],
    });
    expect(topicMembers(result, parent.id)).toEqual(topicMembers(result, first.id));
    expect(result.members.every((member) => member.topic_id !== parent.id)).toBe(true);
  });
});
