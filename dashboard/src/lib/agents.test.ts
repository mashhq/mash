import { expect, test } from "vitest";
import { agentInfo, agentNamed, isAgent } from "./agents";

test("a recorder's name finds its agent by id or by the name shown for it", () => {
  expect(agentNamed("Claude Code")).toBe("claude-code");
  expect(agentNamed("codex")).toBe("codex");
  expect(agentNamed(" github copilot ")).toBe("copilot");
  expect(agentNamed("sam")).toBeUndefined();
  expect(agentNamed("")).toBeUndefined();
});

test("exporter choices retain their names and validate the namespace", () => {
  expect(isAgent("custom:reference")).toBe(true);
  expect(isAgent("custom:../../other")).toBe(false);
  expect(isAgent("custom:UPPER")).toBe(false);
  expect(agentInfo("custom:reference").name).toBe("reference");
  expect(agentNamed("custom:reference")).toBe("custom:reference");
});
