import { describe, expect, it } from "vitest";
import { appliedHref, chatsParams, parseApplied, sameSearch } from "./search";

describe("applied searches", () => {
  it("round-trips a search through its address", () => {
    const applied = parseApplied(
      "q=qdrant+filter&intent=exact-mention&agent=codex,claude-code&machine=xenia&days=7&offset=40",
    );
    expect(applied).toEqual({
      query: "qdrant filter",
      intent: "exact-mention",
      agents: ["codex", "claude-code"],
      machines: ["xenia"],
      projects: [],
      days: 7,
      sort: "new",
      rank: "relevance",
      offset: 40,
      subagents: "folded",
      subagentHits: "hidden",
      show: "all",
    });
    expect(parseApplied(appliedHref(applied).split("?")[1] ?? "")).toEqual(applied);
    expect(appliedHref(parseApplied(""))).toBe("#/search");
    expect(parseApplied("subagents=shown").subagents).toBe("shown");
    expect(parseApplied("subagents=sideways").subagents).toBe("folded");
    expect(appliedHref(parseApplied("subagents=shown"))).toBe("#/search?subagents=shown");
    // Subagent chats are left out of a query's results unless asked for.
    expect(parseApplied("q=x").subagentHits).toBe("hidden");
    expect(parseApplied("q=x&subagent_hits=included").subagentHits).toBe("included");
    expect(parseApplied("q=x&subagent_hits=sideways").subagentHits).toBe("hidden");
    expect(appliedHref(parseApplied("q=x&subagent_hits=included"))).toBe(
      "#/search?q=x&subagent_hits=included",
    );
    // Which results are shown is part of the address but not of the search.
    expect(parseApplied("q=x&show=memory").show).toBe("memory");
    expect(parseApplied("q=x&show=sideways").show).toBe("all");
    expect(parseApplied("show=memory").show).toBe("all");
    expect(appliedHref(parseApplied("q=x&show=chats"))).toBe("#/search?q=x&show=chats");
    expect(sameSearch(parseApplied("q=x&show=memory"), parseApplied("q=x"))).toBe(true);
    expect(chatsParams("q=x+y&show=memory&offset=10")).toBe("q=x+y&offset=10");
    expect(chatsParams("q=x+y&offset=10")).toBe("q=x+y&offset=10");
    // Without a query there are no results to include anything in.
    expect(appliedHref(parseApplied("subagent_hits=included"))).toBe("#/search");
  });
  it("ignores values the controls cannot produce", () => {
    const applied = parseApplied("agent=shell,codex&days=13&sort=sideways&offset=-5");
    expect(applied.agents).toEqual(["codex"]);
    expect(applied.days).toBeNull();
    expect(applied.sort).toBe("new");
    expect(parseApplied("rank=sideways").rank).toBe("relevance");
    expect(parseApplied("q=x&rank=recent").rank).toBe("recent");
    expect(parseApplied("q=x&intent=unknown").intent).toBe("default");
    expect(parseApplied("intent=related-discussion").intent).toBe("default");
    expect(applied.offset).toBe(0);
  });
  it("treats a page change as the same search and a filter change as a new one", () => {
    const first = parseApplied("q=tabs&machine=xenia");
    expect(sameSearch(first, { ...first, offset: 25 })).toBe(true);
    expect(sameSearch(first, { ...first, machines: [] })).toBe(false);
    expect(sameSearch(first, { ...first, sort: "old" })).toBe(false);
    expect(sameSearch(first, { ...first, rank: "recent" })).toBe(false);
    expect(sameSearch(first, { ...first, intent: "related-discussion" })).toBe(false);
  });
});
