import { afterEach, describe, expect, it } from "vitest";
import { changeProject, projectsAnswer, resetProjects } from "../demo/projects";
import type { Group } from "./browse";
import { weeklyActivity } from "./projectActivity";
import {
  folderOf,
  identifierOf,
  knownBy,
  moveSummary,
  type Project,
  parseProjects,
  projectChoices,
  scopeOf,
  unassigned,
} from "./projects";
import type { ChatSummary } from "./types";

const project = (overrides: Partial<Project> = {}): Project => ({
  key: "github.com/acme/atlas",
  name: "atlas",
  colour: null,
  icon: null,
  aliases: [],
  chats: 0,
  records: 0,
  ...overrides,
});
const chat = (machine: string, folder: string, updatedMs = 0): ChatSummary =>
  ({ id: `${machine}${folder}`, machine, project: folder, updatedMs }) as ChatSummary;
const group = (chats: ChatSummary[]): Group => ({ chats }) as unknown as Group;

describe("project keys", () => {
  it("tell a folder on a machine from a repository address", () => {
    expect(folderOf("laptop:/home/sam/notes")).toEqual({
      machine: "laptop",
      path: "/home/sam/notes",
    });
    expect(folderOf("desk:c:/work/notes")).toEqual({ machine: "desk", path: "c:/work/notes" });
    expect(folderOf("github.com/acme/atlas")).toBeNull();
    expect(folderOf("https://github.com/acme/atlas")).toBeNull();
    expect(identifierOf("laptop:/srv/x")).toEqual({
      kind: "folder",
      node_id: "laptop",
      path: "/srv/x",
    });
    expect(scopeOf("github.com/acme/atlas")).toEqual({
      kind: "repository",
      identity: "github.com/acme/atlas",
    });
  });

  it("call a folder unassigned until the person names, styles or joins it", () => {
    const key = "laptop:/home/sam/scratch/tmp";
    expect(unassigned(key, undefined)).toBe(true);
    expect(unassigned(key, project({ key, name: "tmp" }))).toBe(true);
    expect(unassigned(key, project({ key, name: "Scratch" }))).toBe(false);
    expect(unassigned(key, project({ key, name: "tmp", colour: "chart-2" }))).toBe(false);
    expect(unassigned("github.com/acme/atlas", undefined)).toBe(false);
  });
});

describe("Also known as", () => {
  it("lists addresses, then folders per machine, with worktrees as one row", () => {
    const atlas = project({
      aliases: [
        {
          identifier: { kind: "repository", address: "github.com/sam/atlas" },
          source: "detected",
          createdAt: 1,
        },
        {
          identifier: { kind: "folder", node_id: "laptop", path: "/home/sam/tmp-atlas" },
          source: "confirmed",
          createdAt: 2,
        },
      ],
    });
    const chats = [
      chat("laptop", "/home/sam/code/atlas"),
      chat("laptop", "/home/sam/wt/a"),
      chat("laptop", "/home/sam/wt/b"),
      chat("laptop", "/home/sam/wt/b"),
      chat("desktop", "/src/atlas"),
    ];
    const known = knownBy(atlas.key, atlas, group(chats));
    expect(known.map((entry) => entry.title)).toEqual([
      "Repository addresses",
      "Folders on laptop",
      "Folders on desktop",
    ]);
    expect(known[0]?.rows.map((row) => [row.label, row.how, !!row.alias])).toEqual([
      ["github.com/acme/atlas", "found", false],
      ["github.com/sam/atlas", "found", true],
    ]);
    expect(known[1]?.rows.map((row) => [row.label, row.detail, row.how])).toEqual([
      ["/home/sam/tmp-atlas", "Joined to this project", "added"],
      ["/home/sam/code/atlas", "1 chat", "found"],
      ["2 worktrees under /home/sam/wt", "3 chats", "found"],
    ]);
  });
});

describe("choices and summaries", () => {
  it("offers named projects and repositories, never a stray folder or itself", () => {
    const listed = [project({ key: "github.com/acme/atlas", name: "Atlas" })];
    const groups = [
      { key: "github.com/acme/beacon", name: "beacon", chats: [chat("laptop", "/b")] },
      { key: "laptop:/tmp", name: "tmp", chats: [chat("laptop", "/tmp")] },
    ];
    expect(projectChoices(listed, groups).map((choice) => choice.name)).toEqual([
      "Atlas",
      "beacon",
    ]);
    expect(projectChoices(listed, groups, ["github.com/acme/atlas"]).map((c) => c.key)).toEqual([
      "github.com/acme/beacon",
    ]);
  });

  it("says what a move takes in words", () => {
    const moved = { decisions: 2, preferences: 1, notes: 0 } as Parameters<typeof moveSummary>[0];
    expect(moveSummary(moved)).toBe("2 decisions and 1 preference");
    expect(moveSummary({ ...moved, decisions: 0, preferences: 0 })).toBe("No memory");
  });

  it("counts chats by the week they were last active, in the home time zone", () => {
    const now = Date.parse("2026-12-10T12:00:00Z");
    const weeks = weeklyActivity(
      [
        { updatedMs: Date.parse("2026-12-07T08:00:00Z") },
        { updatedMs: Date.parse("2026-12-06T23:30:00Z") },
        { updatedMs: Date.parse("2026-11-30T10:00:00Z") },
      ],
      now,
      "Pacific/Auckland",
      3,
    );
    // 23:30 UTC on Sunday is Monday in Auckland, so it counts in that week.
    expect(weeks).toEqual([
      { label: "Nov 23", chats: 0 },
      { label: "Nov 30", chats: 1 },
      { label: "Dec 7", chats: 2 },
    ]);
  });
});

describe("the demo's projects", () => {
  afterEach(resetProjects);
  const now = Date.parse("2026-12-10T12:00:00Z");

  it("hold a change to the projects the page read, and preview a move first", () => {
    const read = parseProjects(projectsAnswer(now));
    const storefront = read.projects.find((entry) => entry.name === "storefront");
    expect(storefront?.aliases[0]?.source).toBe("detected");
    const describe = {
      revision: read.revision,
      move: null,
      change: {
        action: "describe" as const,
        project: identifierOf(storefront?.key ?? ""),
        name: "Shop",
        colour: null,
        icon: null,
      },
    };
    expect(changeProject(describe)).toEqual({ changed: { changed: true } });
    // The same page, now out of date, is refused.
    expect(typeof changeProject(describe)).toBe("string");
    const next = parseProjects(projectsAnswer(now));
    expect(next.projects.find((entry) => entry.key === storefront?.key)?.name).toBe("Shop");
    const move = { from: scopeOf(storefront?.key ?? ""), to: { kind: "personal" as const } };
    const preview = changeProject({ revision: "any", change: null, move });
    if (typeof preview === "string" || !preview.moved) throw new Error("no preview");
    expect(preview.moved.moved).toBe(false);
    const confirmed = changeProject({
      revision: next.revision,
      change: null,
      move: { ...move, confirm: preview.moved.revision },
    });
    expect(typeof confirmed !== "string" && confirmed.moved?.moved).toBe(true);
  });
});
