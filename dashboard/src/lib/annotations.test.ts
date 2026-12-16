import { describe, expect, it } from "vitest";
import { storyAnnotation, storyChatTopics, storyEstimate, storyRun } from "../stories/fixtures";
import {
  blocked,
  cost,
  estimateLine,
  facts,
  label,
  runLine,
  serviceLine,
  subjectName,
  subjectsLine,
  tokens,
  topicChoices,
  topicPath,
  topicsLine,
} from "./annotations";

describe("annotation estimates", () => {
  it("say what is sent where, what it costs and what is skipped", () => {
    expect(estimateLine(storyEstimate())).toBe(
      "38 chats (96 chapters to note) to models.example.com, about 446k tokens, about $0.31 · 5 already annotated, 3 left out",
    );
    expect(
      estimateLine(storyEstimate({ cost_usd: null, current: 0, excluded: 0, chapters: 0 })),
    ).toBe("38 chats to models.example.com, about 446k tokens");
    expect(estimateLine(storyEstimate({ to_annotate: 0 }))).toMatch(/^Nothing to send/);
  });

  it("are refused over the run or monthly limit, or with nothing to do", () => {
    expect(blocked(storyEstimate())).toBeUndefined();
    expect(blocked(storyEstimate({ to_annotate: 260 }))).toMatch(/at most 200 chats/);
    expect(blocked(storyEstimate({ month_limit: 400_000 }))).toMatch(/monthly|month's/);
    expect(blocked(storyEstimate({ to_annotate: 0, excluded: 0 }))).toMatch(/already annotated/);
  });

  it("round tokens and costs as the estimates they are", () => {
    expect(tokens(950)).toBe("about 950 tokens");
    expect(tokens(12_400)).toBe("about 12k tokens");
    expect(tokens(1_260_000)).toBe("about 1.3M tokens");
    expect(cost(undefined)).toBeUndefined();
    expect(cost(0.004)).toBe("under $0.01");
    expect(cost(1.234)).toBe("about $1.23");
  });
});

describe("annotation runs", () => {
  it("read as one line by state", () => {
    expect(runLine(storyRun())).toBe("Annotating · 22 of 41 chats (41 of 96 chapters), 1 failed");
    expect(runLine(storyRun({ state: "finished", done: 37, cost_usd: 0.29 }))).toBe(
      "Annotated 37 chats, 1 failed · about 212k tokens, about $0.29",
    );
    // What the service said it charged reads as charged, not as an estimate.
    expect(
      runLine(
        storyRun({
          state: "finished",
          done: 37,
          cost_usd: 0.29,
          charged_cost_usd: 0.29,
          cost_estimated: false,
        }),
      ),
    ).toBe("Annotated 37 chats, 1 failed · about 212k tokens, $0.29 charged");
    expect(runLine(storyRun({ state: "stopped", message: "No credit." }))).toMatch(
      /: No credit\.$/,
    );
    expect(runLine(storyRun({ state: "interrupted" }))).toMatch(/^Interrupted/);
  });
});

describe("annotations", () => {
  it("list facts by facet and name their words", () => {
    const annotation = storyAnnotation();
    expect(facts(annotation, "choice")).toHaveLength(2);
    expect(facts(annotation, "goal")[0]?.message_id).toBe("sign-in-1");
    expect(label("fix_bug")).toBe("Fix a bug");
    expect(label("unknown_word")).toBe("unknown_word");
  });
});

describe("the setting's quiet line", () => {
  const status = (enabled: boolean, month?: { input_tokens: number; output_tokens: number }) =>
    ({ enabled, ...(month ? { month } : {}) }) as Parameters<typeof serviceLine>[0];
  it("says when a change waits for the service to start again", () => {
    expect(serviceLine(status(false), true)).toContain("mash services start");
    expect(serviceLine(status(true), false)).toContain("still annotates");
  });
  it("is quiet when off, and says this month's spend when on", () => {
    expect(serviceLine(status(false), false)).toBe("");
    expect(serviceLine(status(true, { input_tokens: 0, output_tokens: 0 }), true)).toBe(
      "Nothing sent this month",
    );
    expect(
      serviceLine(status(true, { input_tokens: 1_000_000, output_tokens: 200_000 }), true),
    ).toBe("This month: about 1.2M tokens");
  });
});

describe("topics", () => {
  const grouping = {
    phrases: 40,
    unplaced: 12,
    expected: 7,
    rebuild: true,
    topics: 6,
    requests: 2,
    input_tokens: 3_000,
    output_tokens: 500,
  };
  it("say what a run does of them, and let a run that only groups them start", () => {
    expect(topicsLine(storyEstimate({ topics: grouping }))).toBe(
      "Then groups your chats' topic phrases into named topics: up to 6 topics in 2 requests, about 4k tokens, included above.",
    );
    expect(topicsLine(storyEstimate({ topics: { ...grouping, rebuild: false } }))).toBe(
      "New topic phrases join the topics there are, without a request.",
    );
    expect(topicsLine(storyEstimate())).toBe("");
    const only = storyEstimate({ to_annotate: 0, excluded: 0, topics: grouping });
    expect(blocked(only)).toBeUndefined();
    expect(estimateLine(only)).toMatch(/^No chats to send; topics to models.example.com/);
    expect(blocked(storyEstimate({ to_annotate: 0, excluded: 0 }))).toBe(
      "Every chat is already annotated.",
    );
  });
  it("say when subjects are merged, and name a choice's subject", () => {
    expect(subjectsLine(storyEstimate())).toBe("");
    expect(subjectsLine(storyEstimate({ subjects: grouping }))).toBe(
      "And merges the spellings of your choices' subjects (pg, Postgres) into one name each: 2 requests, about 4k tokens, included above.",
    );
    const only = storyEstimate({ to_annotate: 0, excluded: 0, subjects: grouping });
    expect(blocked(only)).toBeUndefined();
    const subjects = [
      { variant: "pg", id: "a", title: "PostgreSQL" },
      { variant: "Redis", title: "Redis" },
    ];
    expect(subjectName(subjects, "pg")).toBe("PostgreSQL");
    expect(subjectName(subjects, "Redis")).toBe("");
    expect(subjectName(undefined, "pg")).toBe("");
  });
  it("name a phrase's place and each topic by its path", () => {
    expect(topicPath(storyChatTopics(), "mobile sign-in tokens")).toBe(
      "Storefront accounts › Session token expiry",
    );
    expect(topicPath(storyChatTopics(), "clock skew tests")).toBe("");
    const choices = topicChoices([
      { id: "b", level: 0, parent_id: "a", title: "Qdrant", chats: 2, phrases: 3 },
      { id: "a", level: 1, title: "Search", chats: 4, phrases: 6 },
      { id: "c", level: 0, parent_id: "a", chats: 1, phrases: 1 },
    ]);
    expect(choices).toEqual([
      { id: "a", label: "Search" },
      { id: "b", label: "Search › Qdrant" },
      { id: "c", label: "Search › Unnamed topic" },
    ]);
  });
});
