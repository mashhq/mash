import { describe, expect, it } from "vitest";
import {
  coverageNote,
  focusOf,
  type GraphNode,
  graphHref,
  type Neighbourhood,
  type NodeRef,
  nodeHref,
  nodeId,
  nodeTitle,
  parseNeighbourhood,
} from "./graph";
import { linkGroups, merge, nothingShown, remove, spread } from "./graphShown";

const chat: NodeRef = { kind: "chat", scope: "laptop", key: "sign-in-tokens" };
const project: NodeRef = { kind: "project", scope: "", key: "github.com/harbor-goods/storefront" };
const file: NodeRef = {
  kind: "file",
  scope: "github.com/harbor-goods/storefront",
  key: "src/auth/session.ts",
};

const answer = parseNeighbourhood({
  focus: { ...chat, label: "Move sign-in to short-lived tokens", detail: "claude-code" },
  nodes: [
    { ...project, label: "storefront", chats: 4 },
    { ...file, label: "src/auth/session.ts", chats: 2 },
  ],
  edges: [
    { relation: "in_project", from: chat, to: project },
    {
      relation: "references",
      from: chat,
      to: file,
      detail: "edited",
      evidence: { node: "laptop", chat_id: "sign-in-tokens", message_id: "sign-in-tokens-3" },
    },
  ],
  more: [{ relation: "references", kind: "file", outward: true, shown: 1, total: 5 }],
  coverage: [
    { field: "chapter_notes", chats: 10, current: 4, stale: 1, missing: 5, excluded: 0, failed: 0 },
  ],
});

describe("parseNeighbourhood and merge", () => {
  it("reads the service's answer and draws its nodes around the focus", () => {
    expect(answer.edges[1]?.evidence?.messageId).toBe("sign-in-tokens-3");
    const shown = merge(nothingShown, chat, answer);
    expect(shown.nodes.size).toBe(3);
    expect(shown.places.get(nodeId(chat))).toEqual({ x: 0, y: 0 });
    expect(shown.places.get(nodeId(file))).not.toEqual({ x: 0, y: 0 });
    expect(shown.expanded.get(nodeId(chat))).toHaveLength(1);
  });

  it("keeps a node already drawn where it is when another expansion finds it", () => {
    const first = merge(nothingShown, chat, answer);
    const again: Neighbourhood = {
      focus: null,
      nodes: [first.nodes.get(nodeId(chat)) as GraphNode],
      edges: [],
      more: [],
      coverage: [],
    };
    const second = merge(first, project, again);
    expect(second.places.get(nodeId(chat))).toEqual(first.places.get(nodeId(chat)));
    expect(second.expanded.has(nodeId(project))).toBe(true);
  });

  it("places by identity, the same every time", () => {
    expect(spread("a")).toBe(spread("a"));
    expect(spread("a")).not.toBe(spread("b"));
  });
});

describe("linkGroups and remove", () => {
  const shown = merge(nothingShown, chat, answer);
  it("groups the focus's links by kind and says how many more there are", () => {
    const groups = linkGroups(shown, nodeId(chat));
    expect(groups.map((group) => group.title)).toEqual(["In project", "Touched"]);
    expect(groups[1]?.more).toBe(4);
    const fromFile = linkGroups(shown, nodeId(file));
    expect(fromFile[0]?.title).toBe("Touched by");
  });
  it("takes a node away with its links, and nodes left alone with it", () => {
    const left = remove(shown, nodeId(chat));
    expect(left.nodes.size).toBe(0);
    const kept = remove(shown, nodeId(file));
    expect([...kept.nodes.keys()]).toEqual([nodeId(chat), nodeId(project)]);
  });
});

describe("words and addresses", () => {
  const shown = merge(nothingShown, chat, answer);
  it("names nodes and opens their pages", () => {
    const fileNode = shown.nodes.get(nodeId(file)) as GraphNode;
    expect(nodeTitle(fileNode)).toBe("session.ts");
    expect(nodeHref(fileNode)).toContain("#/ref/file/");
    expect(nodeHref(shown.nodes.get(nodeId(chat)) as GraphNode)).toContain("#/chat/sign-in-tokens");
    expect(focusOf(graphHref(chat).split("?")[1] ?? "")).toEqual(chat);
    expect(focusOf("kind=nothing&key=x")).toBeNull();
    expect(graphHref()).toBe("#/graph");
  });
  it("says what annotation covers only when some chats lack it", () => {
    expect(coverageNote(shown.coverage)).toContain("5 of 10");
    expect(
      coverageNote([
        {
          field: "chapter_notes",
          chats: 3,
          current: 3,
          stale: 0,
          missing: 0,
          excluded: 0,
          failed: 0,
        },
      ]),
    ).toBeNull();
  });
});
