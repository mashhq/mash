import { describe, expect, it } from "vitest";
import { reflectionContext, reflectionDemo, reflectionWriteup } from "../demo/reflection";
import { promptLinks } from "./agentPrompt";
import { parseReflection, topicShares } from "./reflection";
import { actionSheet } from "./reflectionActions";

const period = {
  start: "2026-11-01T00:00:00.000Z",
  end: "2026-12-01T00:00:00.000Z",
  time_zone: "UTC",
};
const context = reflectionContext(period);
const writeup = reflectionWriteup(period);

describe("parseReflection", () => {
  it("reads a written month", () => {
    const reflection = parseReflection({ context, writeup, writeup_state: "current" });
    expect(reflection.state).toBe("current");
    expect(reflection.context.numbers.peak_hour).toBe(16);
    expect(reflection.writeup?.suggestion?.actions.map((action) => action.kind)).toEqual([
      "memory",
      "skill",
      "agents_md",
    ]);
  });

  it("keeps a stale writeup to show beside its warning, and drops one with state none", () => {
    expect(parseReflection({ context, writeup, writeup_state: "stale" }).writeup).not.toBeNull();
    expect(parseReflection({ context, writeup, writeup_state: "none" }).writeup).toBeNull();
    expect(parseReflection({ context, writeup: null, writeup_state: "stale" }).writeup).toBeNull();
  });

  it("refuses what the contract does not allow", () => {
    expect(() => parseReflection({ context, writeup: null, writeup_state: "current" })).toThrow(
      "sent none",
    );
    expect(() => parseReflection({ context, writeup, writeup_state: "fresh" })).toThrow();
    expect(() =>
      parseReflection({
        context: { ...context, format_version: 2 },
        writeup,
        writeup_state: "none",
      }),
    ).toThrow("newer dashboard");
    expect(() =>
      parseReflection({
        context: { ...context, repositories: [{ name: "x", share: 1.5, chats: 1, prompts: 1 }] },
        writeup: null,
        writeup_state: "none",
      }),
    ).toThrow("share");
    expect(() =>
      parseReflection({
        context,
        writeup: {
          ...writeup,
          suggestion: { ...writeup.suggestion, actions: [{ kind: "shell" }] },
        },
        writeup_state: "current",
      }),
    ).toThrow("unknown reflection action");
  });
});

describe("topicShares", () => {
  it("counts each topic's chats against the month's and names its main repository", () => {
    const reflection = parseReflection({ context, writeup, writeup_state: "current" });
    if (!reflection.writeup) throw new Error("written");
    const [billing, signIn] = topicShares(reflection.context, reflection.writeup);
    expect(billing?.share).toBeCloseTo(3 / context.read.chats);
    expect(billing?.repository).toBe("billing-service");
    // Its chats are spread over three repositories, so none is named.
    expect(signIn?.repository).toBeNull();
  });
});

describe("the demo", () => {
  it("answers finished months written and the month in progress unwritten", () => {
    const past = reflectionDemo(new URLSearchParams({ ...period, tz: "UTC" }));
    expect(parseReflection(past.body).state).toBe("current");
    const future = reflectionDemo(
      new URLSearchParams({ start: period.start, end: "2999-01-01T00:00:00.000Z", tz: "UTC" }),
    );
    expect(parseReflection(future.body).state).toBe("none");
    expect(reflectionDemo(new URLSearchParams()).status).toBe(400);
  });

  it("quotes only words its history holds", async () => {
    const { chats } = await import("../demo/history");
    const quotes = [
      ...writeup.observations.flatMap((item) => item.evidence),
      ...writeup.suggestion.evidence,
    ];
    for (const quote of quotes) {
      const chat = chats.find((candidate) => candidate.id === quote.chat_id);
      const position = Number(quote.message_id.slice(quote.chat_id.length + 1));
      expect(chat?.messages[position]?.content).toContain(quote.quote);
    }
  });
});

describe("actions and links", () => {
  it("hands each action to an agent as a prompt, never writing anything", () => {
    const reflection = parseReflection({ context, writeup, writeup_state: "current" });
    const suggestion = reflection.writeup?.suggestion;
    if (!suggestion) throw new Error("suggested");
    const [memory, skill, agentsMd] = suggestion.actions.map((action) =>
      actionSheet(action, reflection.context, suggestion.evidence),
    );
    expect(memory?.prompt).toMatch(/^\/mash:save-memory/);
    expect(memory?.prompt).toContain('"node": "laptop"');
    expect(skill?.download).toBe("SKILL.md");
    expect(agentsMd?.prompt).toContain("```diff");
    expect(agentsMd?.prompt).toContain("wait for my approval");
  });

  it("puts the whole prompt in each app's link", () => {
    const links = promptLinks("/mash:reflect November 2026");
    expect(links.map((link) => link.app)).toEqual(["Claude Code", "Codex"]);
    for (const link of links) expect(link.url).toContain("%2Fmash%3Areflect%20November%202026");
  });
});
