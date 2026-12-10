import { afterEach, describe, expect, it } from "vitest";
import { reflectionContext, reflectionDemo } from "../demo/reflection";
import { reflectionWriteup } from "../demo/reflectionWriteup";
import { promptLinks } from "./agentPrompt";
import { MashError, parseReflection, read } from "./api";
import { areaProjects, areaRows, topicsOf } from "./reflection";
import { actionSheet } from "./reflectionActions";
import { install } from "./transport";

const period = {
  start: "2026-11-01T00:00:00.000Z",
  end: "2026-12-01T00:00:00.000Z",
  time_zone: "UTC",
};
const context = reflectionContext(period);
const writeup = reflectionWriteup(period);
const answer = (state: "none" | "current" | "stale", withWriteup = true) => ({
  context,
  writeup: withWriteup ? writeup : null,
  writeup_state: state,
  stale_reason: state === "stale" ? ("history_changed" as const) : null,
  saved_at: withWriteup ? period.end : null,
});

describe("parseReflection", () => {
  it("reads a written month", () => {
    const reflection = parseReflection(answer("current"));
    expect(reflection.state).toBe("current");
    expect(reflection.savedAt).toBe(period.end);
    expect(reflection.writeup?.frictions[0]?.fix.actions.map((action) => action.kind)).toEqual([
      "memory",
      "skill",
      "agents_md",
    ]);
  });

  it("keeps a stale writeup with its reason, and shows none when there is none", () => {
    const stale = parseReflection(answer("stale"));
    expect(stale.writeup).not.toBeNull();
    expect(stale.staleReason).toBe("history_changed");
    expect(parseReflection(answer("none")).writeup).toBeNull();
    expect(parseReflection(answer("stale", false)).writeup).toBeNull();
  });

  it("refuses a format this dashboard does not know", () => {
    expect(() =>
      parseReflection({ ...answer("none"), context: { ...context, format_version: 3 } }),
    ).toThrow("newer dashboard");
  });
});

describe("topicsOf", () => {
  it("keeps Mash's share and names a repository only when most chats are in it", () => {
    const [billing, signIn] = topicsOf(context, writeup);
    expect(billing?.share).toBeCloseTo(3 / context.read.chats);
    expect(billing?.repository).toBe("billing-service");
    // Its chats are spread over three repositories, so none is named.
    expect(signIn?.repository).toBeNull();
    const [unsaved] = topicsOf(context, {
      ...writeup,
      topics: writeup.topics.map((topic) => ({ ...topic, share: null })),
    });
    expect(unsaved?.share).toBeNull();
  });

  it("puts the largest share first, whatever order the writer named them in", () => {
    const shares = topicsOf(context, { ...writeup, topics: [...writeup.topics].reverse() }).map(
      (topic) => topic.share ?? 0,
    );
    expect(shares).toEqual([...shares].sort((a, b) => b - a));
  });
});

describe("the demo", () => {
  it("answers finished months written and the month in progress unwritten", () => {
    expect(parseReflection(reflectionDemo(period, Date.UTC(2026, 11, 9))).state).toBe("current");
    expect(parseReflection(reflectionDemo(period, Date.UTC(2026, 10, 9))).state).toBe("none");
  });

  it("quotes only words its history holds", async () => {
    const { chats } = await import("../demo/history");
    const quotes = [
      ...writeup.observations.flatMap((item) => item.evidence),
      ...writeup.projects.flatMap((item) => item.tendencies.flatMap((each) => each.evidence)),
      ...writeup.frictions.flatMap((item) => item.evidence),
      ...writeup.automations.flatMap((item) => item.evidence),
    ];
    for (const quote of quotes) {
      const chat = chats.find((candidate) => candidate.id === quote.chat_id);
      const position = Number(quote.message_id.slice(quote.chat_id.length + 1));
      expect(chat?.messages[position]?.content).toContain(quote.quote);
    }
  });
});

describe("a missing runtime", () => {
  afterEach(() => install((path, init) => fetch(path, init)));

  it("is named by the typed error's recommended action", async () => {
    install(() =>
      Promise.resolve(
        new Response(
          JSON.stringify({
            error: {
              kind: "configuration",
              message: "No Mash Insights runtime is running.",
              recommended_action: "insights install",
              retryable: false,
            },
          }),
          { status: 503, headers: { "Content-Type": "application/json" } },
        ),
      ),
    );
    const failure = await read(
      "/api/insights/reflection",
      new URLSearchParams({ start: period.start, end: period.end, tz: "UTC" }),
      new AbortController().signal,
    ).catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(MashError);
    expect(failure).toMatchObject({
      recommendedAction: "insights install",
      detail: "No Mash Insights runtime is running.",
    });
  });
});

describe("areas", () => {
  it("lists the month's areas largest first, or one project's", () => {
    const month = areaRows(writeup.areas, null);
    expect(month[0]).toMatchObject({ area: "reliability", name: "Reliability", share: 0.32 });
    expect(areaProjects(writeup.areas)).toEqual(["billing-service", "storefront", "mobile-app"]);
    const billing = areaRows(writeup.areas, "billing-service");
    expect(billing.map((row) => row.area)).toEqual(["reliability", "security_privacy"]);
    expect(areaRows(writeup.areas, "elsewhere")).toEqual([]);
  });
});

describe("actions and links", () => {
  it("hands each action to an agent as a prompt, never writing anything", () => {
    const friction = writeup.frictions[0];
    const [memory, skill, agentsMd] = (friction?.fix.actions ?? []).map((action) =>
      actionSheet(action, context, friction?.evidence ?? []),
    );
    expect(memory?.prompt).toMatch(/^\/mash:save-memory/);
    expect(memory?.prompt).toContain('"node": "laptop"');
    expect(skill?.download).toBe("SKILL.md");
    expect(agentsMd?.prompt).toContain("```diff");
    expect(agentsMd?.prompt).toContain("wait for my approval");
  });

  it("puts the whole prompt in each app's link", () => {
    const links = promptLinks("/mash:save-memory November 2026");
    expect(links.map((link) => link.app)).toEqual(["Claude Code", "Codex"]);
    for (const link of links) expect(link.url).toContain("%2Fmash%3Asave-memory%20November%202026");
  });
});
