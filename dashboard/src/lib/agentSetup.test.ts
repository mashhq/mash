import { describe, expect, it } from "vitest";
import * as wire from "./agentSetup";
import { setupChain, setupFix } from "./agentSetup";
import { trimmed } from "./trimmed";

const parseSetup = (body: unknown) => wire.parseSetup(trimmed(body));

describe("agent setup", () => {
  const step = (component: string, state: string, message = `${component} ${state}`) => ({
    component,
    state,
    message,
    remediation: state === "present" ? null : `fix ${component}`,
  });
  const agent = (name: string, steps: unknown[], expected = true) => ({
    agent: name,
    expected,
    connected: false,
    steps,
  });
  const setup = (steps: unknown[], name = "codex") =>
    parseSetup({ build: "abcdef1234", agents: [agent(name, steps)] }).agents[0];
  const installed = [
    step("mcp", "present"),
    step("plugin", "present"),
    step("skill", "present"),
    step("hooks", "present"),
    step("hooks", "present"),
  ];

  it("shows a deployed plugin whose hooks still need approval", () => {
    const pending = setup([
      ...installed,
      step("hook_trust", "missing", "No trust record"),
      step("hook_trust", "missing", "No trust record"),
    ]);
    if (!pending) throw new Error("missing agent");
    expect(setupFix(pending, "Codex")?.kind).toBe("approval");
    const chain = setupChain(pending);
    expect(chain.map((part) => [part.label, part.state])).toEqual([
      ["Connection", "ok"],
      ["Plugin", "ok"],
      ["Skill", "ok"],
      ["Hooks", "ok"],
      ["Hook approval", "attention"],
    ]);
    expect(chain.at(-1)?.notes).toEqual([
      { message: "No trust record", remediation: "fix hook_trust" },
    ]);
  });

  it("reports the earliest broken part and omits parts an agent lacks", () => {
    const stale = setup(
      [step("mcp", "present"), step("plugin", "outdated"), step("skill", "missing")],
      "claude-code",
    );
    if (!stale) throw new Error("missing agent");
    expect(setupFix(stale, "Claude Code")?.kind).toBe("plugin");
    expect(setupChain(stale).map((part) => part.label)).toEqual(["Connection", "Plugin", "Skill"]);
  });

  it("answers many failing checks with one cause and one fix", () => {
    const stale = setup(
      [
        step("mcp", "present"),
        step("plugin", "outdated", "version differs"),
        step("skill", "missing", "skill file missing"),
        step("skill", "invalid", "stamp differs"),
        step("hooks", "missing", "SessionStart missing"),
        step("hooks", "missing", "Stop missing"),
      ],
      "claude-code",
    );
    if (!stale) throw new Error("missing agent");
    const fix = setupFix(stale, "Claude Code");
    expect(fix).toMatchObject({ deploy: true, command: "mash init --yes --no-index", checks: 5 });
    expect(fix?.cause).toContain("does not match the Mash installed");

    const pending = setup([...installed, step("hook_trust", "missing", "No trust record")]);
    if (!pending) throw new Error("missing agent");
    expect(setupFix(pending, "Codex")).toMatchObject({ deploy: false, command: null, checks: 1 });
    const absent = setup([step("mcp", "missing", "not registered")]);
    if (!absent) throw new Error("missing agent");
    expect(setupFix(absent, "Codex")).toMatchObject({ deploy: false, checks: 1 });
    const ready = setup(installed);
    if (!ready) throw new Error("missing agent");
    expect(setupFix(ready, "Codex")).toBeNull();
  });

  it("does not present an approval it cannot verify as a failure", () => {
    const approved = setup([...installed, step("hook_trust", "unverified", "Record exists")]);
    if (!approved) throw new Error("missing agent");
    expect(setupFix(approved, "Codex")).toBeNull();
    expect(setupChain(approved).at(-1)?.state).toBe("unverified");
    const absent = parseSetup({ build: "b", agents: [agent("codex", [], false)] }).agents[0];
    if (!absent) throw new Error("missing agent");
    expect(setupFix(absent, "Codex")).toBeNull();
  });
});
