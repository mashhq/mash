import { describe, expect, it } from "vitest";
import type { Setup } from "./agentSetup";
import { agentIssues, healthAreas, joined, olderSessions, serviceIssues } from "./health";
import type { Machine, Service } from "./services.svelte";
import type { Status } from "./status";

const present = (component: Setup["agents"][number]["steps"][number]["component"]) => ({
  component,
  state: "present" as const,
  message: `${component} found`,
  remediation: null,
});
const stalePlugin = {
  component: "skill" as const,
  state: "outdated" as const,
  message: "Plugin declares a different tool contract.",
  remediation: "Update the Mash CLI.",
};
const unverified = {
  component: "hook_trust" as const,
  state: "unverified" as const,
  message: "Only Codex can verify this.",
  remediation: "Open /hooks in Codex.",
};
function setup(agents: Setup["agents"]): Setup {
  return { build: "abcdef12", agents };
}
const ready = (
  agent: Setup["agents"][number]["agent"],
  extra: Setup["agents"][number]["steps"] = [],
) => ({
  agent,
  expected: true,
  connected: true,
  steps: [present("mcp"), present("plugin"), present("skill"), ...extra],
});

function service(change: Partial<Service>): Service {
  return {
    id: "s",
    name: "Service",
    kind: "server",
    state: "healthy",
    summary: "Running",
    checked_at: 1,
    pid: null,
    actions: [],
    control_note: "",
    diagnostics: [],
    logs_available: false,
    control_revision: null,
    compatibility: null,
    ...change,
  };
}
function machine(id: string, services: Service[], reachable = true): Machine {
  return { id, platform: "linux", checked_at: 1, reachable, services, warnings: [] };
}
const status = {
  ready: true,
  server: null,
  chats: 21,
  messages: 400,
  machines: [],
  uploads: null,
  rereads: [],
  uploadError: null,
  watching: true,
  configuration: {
    path: "/c.toml",
    loaded: true,
    providers: [],
    sinceDays: null,
    recordsEnabled: true,
    redactOutput: true,
    redactPublication: true,
  },
} as unknown as Status;

describe("health", () => {
  it("joins names as a sentence does", () => {
    expect(joined(["a"])).toBe("a");
    expect(joined(["a", "b", "c"])).toBe("a, b and c");
  });

  it("gives agents needing the same fix one issue, and none for an approval only the agent can verify", () => {
    const issues = agentIssues(
      setup([
        { ...ready("codex"), steps: [present("mcp"), present("plugin"), stalePlugin, unverified] },
        { ...ready("claude-code"), steps: [present("mcp"), present("plugin"), stalePlugin] },
        ready("cursor", [unverified]),
      ]),
      "xenia",
    );
    expect(issues).toHaveLength(1);
    expect(issues[0]?.text).toBe(
      "The Mash plugin in Codex and Claude Code does not match the Mash installed on xenia.",
    );
    expect(issues[0]?.fix).toMatchObject({
      kind: "plugin",
      machine: "xenia",
      agents: "Codex and Claude Code",
    });
  });

  it("says older agent sessions once, however many there are", () => {
    const old = (pid: number) =>
      service({
        id: `runtime-${pid}`,
        kind: "mcp",
        state: "degraded",
        summary: "Running · older build",
      });
    const local = machine("xenia", [old(1), old(2)]);
    expect(olderSessions(local)).toBe(
      "2 agent sessions still use an older Mash; they update when those sessions restart.",
    );
    expect(serviceIssues([local])).toEqual([]);
  });

  it("merges services with one cause and machines that did not answer", () => {
    const shared = (id: string) =>
      service({
        id,
        name: `Shared history · ${id}`,
        state: "unknown",
        summary: "Schema compatibility needs attention",
      });
    const issues = serviceIssues([
      machine("xenia", [
        shared("a"),
        shared("b"),
        service({
          id: "q",
          kind: "qdrant",
          state: "stopped",
          summary: "Stopped",
          actions: ["start"],
        }),
      ]),
      machine("mac", [], false),
      machine("mini", [], false),
    ]);
    expect(issues.map((issue) => issue.text)).toEqual([
      "mac and mini could not be reached.",
      "Service on xenia: Stopped.",
      "Shared history · a and Shared history · b on xenia: Schema compatibility needs attention.",
    ]);
    expect(issues[1]?.fix.kind).toBe("service");
  });

  it("keeps a healthy single machine to quiet lines, problems first", () => {
    const local = machine("xenia", [
      service({
        id: "watcher-leadership",
        kind: "watcher",
        state: "stopped",
        summary: "Not running",
      }),
      service({ id: "dashboard", kind: "dashboard" }),
    ]);
    const healthy = healthAreas({
      local: "xenia",
      status,
      machines: [local],
      setup: setup([ready("codex")]),
    });
    expect(healthy.map((area) => [area.key, area.tone, area.text])).toEqual([
      ["agents", "ok", "Codex ready"],
      ["service", "ok", "Running"],
      ["watcher", "idle", "Off"],
      ["search", "ok", "Ready"],
      ["machines", "idle", "This machine only"],
    ]);
    expect(healthy.flatMap((area) => area.issues)).toEqual([]);

    const broken = healthAreas({
      local: "xenia",
      status: { ...status, ready: false },
      machines: [local],
      setup: setup([
        { ...ready("codex"), steps: [present("mcp"), present("plugin"), stalePlugin] },
      ]),
    });
    expect(broken.map((area) => [area.key, area.tone])).toEqual([
      ["search", "bad"],
      ["agents", "warn"],
      ["service", "ok"],
      ["watcher", "idle"],
      ["machines", "idle"],
    ]);
  });

  it("says what was not checked rather than guessing", () => {
    expect(healthAreas({ local: "" }).every((area) => area.tone === "unknown")).toBe(true);
  });
});
