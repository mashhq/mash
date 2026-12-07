import { expect, test } from "vitest";
import { agents } from "./agents";
import * as wire from "./setup";
import { answersOf, opensOnSetup, problem, shortPath, stepWord, summary } from "./setup";
import { trimmed } from "./trimmed";
import type { Agent } from "./types";

const names = Object.fromEntries(
  Object.entries(agents).map(([agent, info]) => [agent, info.name]),
) as Record<Agent, string>;
const parseFirstRun = (answer: unknown) => wire.parseFirstRun(trimmed(answer));
const body = {
  path: "/h/.mash/config.toml",
  revision: "",
  configured: false,
  editable: true,
  histories: {
    "claude-code": { indexed: true, roots: ["/h/.claude/projects"] },
    codex: { indexed: true, roots: ["/h/.codex/sessions"] },
    "not-an-agent": { indexed: true, roots: [] },
  },
  since_days: 90,
  integrations: [
    { agent: "claude-code", installed: true, connected: false },
    { agent: "codex", installed: false, connected: false },
  ],
  server: {
    url: "http://127.0.0.1:8080",
    node: "desk",
    group: "home",
    state: "ready",
    message: null,
  },
  connected: true,
  index: { state: "idle" },
};

test("a first setup indexes detected histories without connecting installed agents", () => {
  const setup = parseFirstRun(body);
  expect(setup.histories.map((entry) => entry.agent)).toEqual(["claude-code", "codex"]);
  const answers = answersOf(setup);
  expect(answers).toEqual({
    agents: { "claude-code": true, codex: true },
    sinceDays: 90,
    connect: [],
  });
  expect(problem(setup, answers)).toBe("");
});

test("setup retains recorded connections when their command is available", () => {
  const setup = parseFirstRun({
    ...body,
    configured: true,
    integrations: [
      { agent: "claude-code", installed: true, connected: true },
      { agent: "codex", installed: true, connected: false },
      { agent: "copilot", installed: false, connected: true },
    ],
  });
  expect(answersOf(setup).connect).toEqual(["claude-code"]);
});

test("answers that cannot be saved say why", () => {
  const setup = parseFirstRun(body);
  const answers = answersOf(setup);
  answers.agents = { "claude-code": false, codex: false };
  expect(problem(setup, answers)).toMatch(/at least one/);
  answers.agents.codex = true;
  answers.sinceDays = 0;
  expect(problem(setup, answers)).toMatch(/between 1 and 36,500/);
  answers.sinceDays = null;
  expect(problem(setup, answers)).toBe("");
  expect(problem(parseFirstRun({ ...body, histories: {} }), answers)).toMatch(/No agent history/);
});

test("the review names each answer in the page's words", () => {
  const setup = parseFirstRun(body);
  const answers = answersOf(setup);
  answers.agents.codex = false;
  answers.sinceDays = null;
  expect(summary(setup, answers, names)).toEqual([
    { label: "configuration file", value: "/h/.mash/config.toml" },
    { label: "histories to index", value: "Claude Code" },
    { label: "history range", value: "all history" },
    { label: "connect Mash to", value: "no agents" },
  ]);
});

test("the first index is read in each of its states", () => {
  const index = (state: unknown) => parseFirstRun({ ...body, index: state }).index;
  expect(index({ state: "running" })).toEqual({ state: "running" });
  expect(index({ state: "skipped", reason: "no Qdrant" })).toEqual({
    state: "skipped",
    reason: "no Qdrant",
  });
  expect(
    index({ state: "finished", ok: true, uploaded_sources: 3, unchanged_sources: 150 }),
  ).toEqual({
    state: "finished",
    ok: true,
    uploadedSources: 3,
    unchangedSources: 150,
    message: null,
  });
});

test("each step of connecting an agent has a plain word", () => {
  expect(stepWord({ state: "done", command: "c" })).toEqual({ ok: true, word: "added" });
  expect(stepWord({ state: "already-present" }).ok).toBe(true);
  expect(stepWord({ state: "failed", command: "c", message: "m" }).ok).toBe(false);
});

test("only a first visit to the front page of an unconfigured, private dashboard opens on setup", () => {
  const fresh = parseFirstRun(body);
  expect(opensOnSetup(fresh, "overview", false)).toBe(true);
  expect(opensOnSetup(fresh, "overview", true)).toBe(false);
  expect(opensOnSetup(fresh, "search", false)).toBe(false);
  expect(opensOnSetup(parseFirstRun({ ...body, configured: true }), "overview", false)).toBe(false);
  // Upgraded from a release that kept history on the computer: configured,
  // with no service named yet.
  const upgraded = parseFirstRun({ ...body, configured: true, connected: false, server: null });
  expect(opensOnSetup(upgraded, "overview", false)).toBe(true);
  expect(opensOnSetup(parseFirstRun({ ...body, editable: false }), "overview", false)).toBe(false);
});

test("a history location is shown on one line, ending in the folders that identify it", () => {
  expect(shortPath("/home/sam/.claude/projects")).toBe("~/.claude/projects");
  expect(shortPath("/Users/sam/.codex/sessions")).toBe("~/.codex/sessions");
  expect(shortPath("C:\\Users\\sam\\.codex\\sessions")).toBe("~\\.codex\\sessions");
  expect(shortPath("/srv/data/archives/2026/agents/claude/projects")).toBe(
    "…/2026/agents/claude/projects",
  );
  expect(shortPath("/home/sam/Library/Application Support/Cursor/User")).toBe(
    "…/Application Support/Cursor/User",
  );
  expect(shortPath("/short")).toBe("/short");
});
