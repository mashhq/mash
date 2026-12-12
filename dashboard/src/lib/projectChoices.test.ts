import { describe, expect, it } from "vitest";
import { names, pinnedFirst, sidebarProjects, withoutHidden } from "./projectChoices.svelte";

const projects = ["/a", "/b", "/c", "/d"].map((key) => ({ key }));
const keys = (list: { key: string }[]) => list.map((project) => project.key);

describe("project choices", () => {
  it("put pinned projects first, in the order they were pinned, then the rest", () => {
    expect(keys(pinnedFirst(projects, ["/c", "/a"]))).toEqual(["/c", "/a", "/b", "/d"]);
  });

  it("leave out a pin with no chats in view", () => {
    expect(keys(pinnedFirst(projects, ["/gone", "/d"]))).toEqual(["/d", "/a", "/b", "/c"]);
  });

  it("leave hidden projects out of the list", () => {
    expect(keys(withoutHidden(projects, ["/b"]))).toEqual(["/a", "/c", "/d"]);
  });

  it("fill the sidebar with pins first, never cut them, and skip hidden projects", () => {
    expect(keys(sidebarProjects(projects, { pinned: ["/d"], hidden: [] }, 2))).toEqual([
      "/d",
      "/a",
    ]);
    expect(keys(sidebarProjects(projects, { pinned: ["/d", "/c", "/b"], hidden: [] }, 2))).toEqual([
      "/d",
      "/c",
      "/b",
    ]);
    expect(keys(sidebarProjects(projects, { pinned: [], hidden: ["/a", "/b"] }, 2))).toEqual([
      "/c",
      "/d",
    ]);
  });

  it("hold a choice made by folder for the project whose chats ran there", () => {
    const atlas = { key: "github.com/atlas/atlas", folders: [["/src/atlas", 3] as const] };
    const notes = { key: "desk:/src/notes", folders: [["/src/notes", 1] as const] };
    expect(names(["/src/atlas"], atlas)).toBe(true);
    expect(names(["github.com/atlas/atlas"], atlas)).toBe(true);
    expect(names(["/src/atlas"], notes)).toBe(false);
    expect(pinnedFirst([notes, atlas], ["/src/atlas"])).toEqual([atlas, notes]);
    expect(withoutHidden([notes, atlas], ["/src/notes"])).toEqual([atlas]);
  });
});
