import { describe, expect, it } from "vitest";
import type { Catalog } from "./api";
import { recordSource } from "./records";
import {
  inScope,
  parseScope,
  scopeCatalog,
  scopeName,
  scopeSentence,
  scopeText,
  withoutScope,
} from "./scope.svelte";
import type { ChatSummary } from "./types";

const chat = (id: string, machine: string): ChatSummary => ({
  id,
  title: id,
  agent: "codex",
  machine,
  project: "",
  projectKey: "",
  projectName: "",
  updatedAt: "",
});
describe("machine scope", () => {
  it("round trips machine filters in links", () => {
    for (const text of ["all", "node:xenia"])
      expect(scopeText(parseScope(text) ?? { kind: "all" })).toBe(text);
    for (const text of ["", "node:", "everything", null]) expect(parseScope(text)).toBeNull();
  });
  it("maps an earlier local filter to its machine and preserves named filters", () => {
    expect(parseScope("local", "laptop")).toEqual({ kind: "node", node: "laptop" });
    expect(parseScope("node:desk")).toEqual({ kind: "node", node: "desk" });
  });
  it("filters history and memories by the same machine", () => {
    const chats = [chat("a", "laptop"), chat("b", "xenia"), chat("c", "desk")];
    const catalog: Catalog = { chats, all: chats, folded: 0, localNode: "laptop", warnings: [] };
    expect(scopeCatalog(catalog, { kind: "all" }).chats).toEqual(chats);
    const scope = { kind: "node", node: "desk" } as const;
    expect(scopeCatalog(catalog, scope).chats.map((item) => item.id)).toEqual(["c"]);
    expect(inScope(chat("x", "xenia"), scope)).toBe(false);
    expect(recordSource(scope)).toEqual({ node: "desk" });
    expect(recordSource({ kind: "all" })).toEqual({});
  });
  it("names machines and server history", () => {
    expect(scopeName({ kind: "node", node: "xenia" })).toBe("xenia");
    expect(scopeName({ kind: "all" })).toBe("All machines");
    expect(scopeSentence({ kind: "node", node: "desk" })).toBe("History from desk.");
  });
  it("removes scope before a page reads its own parameters", () => {
    expect(withoutScope("#/records?scope=all")).toBe("#/records");
    expect(withoutScope("#/search?q=x&scope=node%3Adesk")).toBe("#/search?q=x");
    expect(withoutScope("#/search?q=x")).toBe("#/search?q=x");
  });
});
