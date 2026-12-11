// What an agent's integration with Mash looks like on one machine, as that
// machine's own Mash inspected it: read, put in install order, and reduced to
// the one thing to do about it.
import { queryOptions } from "@tanstack/svelte-query";
import { stableRead } from "./queries";
import type { Answer, Wire } from "./routes";
import { get } from "./services.svelte";

type SetupComponent = Wire["Component"];
type SetupState = Wire["SetupState"];
interface SetupStep {
  component: SetupComponent;
  state: SetupState;
  message: string;
  remediation: string | null;
}
export interface AgentSetup {
  agent: Wire["SetupAgent"];
  expected: boolean;
  connected: boolean;
  steps: SetupStep[];
}
/** One machine's agent integrations, as its own Mash binary inspected them. */
export interface Setup {
  build: string;
  agents: AgentSetup[];
}
export function parseSetup(row: Answer<"/api/services/installation">): Setup {
  return {
    build: row.build,
    agents: row.agents.map((agent) => ({
      ...agent,
      steps: agent.steps.map((step) => ({ ...step, remediation: step.remediation ?? null })),
    })),
  };
}

type SetupPartState = "ok" | "attention" | "unverified";
export interface SetupPart {
  label: string;
  state: SetupPartState;
  /** What needs doing, shortest first, without repeats. */
  notes: { message: string; remediation: string | null }[];
}
const attention: readonly SetupState[] = ["missing", "disabled", "invalid", "outdated", "failed"];
const parts: readonly { component: SetupComponent; label: string }[] = [
  { component: "mcp", label: "Connection" },
  { component: "plugin", label: "Plugin" },
  { component: "skill", label: "Skill" },
  { component: "hooks", label: "Hooks" },
  { component: "hook_trust", label: "Hook approval" },
];
/**
 * An agent's integration in the order it is installed: each part depends on
 * the ones before it. A part the agent has no concept of is left out.
 */
export function setupChain(agent: AgentSetup): SetupPart[] {
  return parts.flatMap(({ component, label }) => {
    const steps = agent.steps.filter((step) => step.component === component);
    if (steps.length === 0) return [];
    const failing = steps.filter((step) => attention.includes(step.state));
    const state: SetupPartState =
      failing.length > 0
        ? "attention"
        : steps.some((step) => step.state === "unverified")
          ? "unverified"
          : "ok";
    const seen = new Set<string>();
    const notes = (state === "ok" ? [] : state === "attention" ? failing : steps)
      .filter((step) => state === "attention" || step.state === "unverified")
      .filter((step) => !seen.has(step.message) && seen.add(step.message))
      .map(({ message, remediation }) => ({ message, remediation }));
    return [{ label, state, notes }];
  });
}
/** The one thing to do about an agent's setup, however many checks failed. */
export interface SetupFix {
  /** Which remedy this is, so agents needing the same one share it. */
  kind: "approval" | "connection" | "plugin";
  /** What is wrong, in a sentence. */
  cause: string;
  /** What to do, in order. */
  steps: string[];
  /** A command to run on that machine, when one does the job. */
  command: string | null;
  /** Which step the command belongs to, counted from zero. */
  commandStep: number;
  /** Whether updating Mash on the machine is part of the fix. */
  deploy: boolean;
  /** How many separate checks this one fix answers. */
  checks: number;
}
/**
 * Failing checks share a cause far more often than not: a plugin that does not
 * match the installed Mash fails its version, its skill and every hook at
 * once. This names the earliest broken part and the one remedy for it.
 */
export function setupFix(agent: AgentSetup, name: string): SetupFix | null {
  if (!agent.expected) return null;
  const chain = setupChain(agent);
  const failing = chain.filter((part) => part.state === "attention");
  const first = failing[0];
  if (!first) return null;
  const checks = failing.reduce((total, part) => total + part.notes.length, 0);
  if (first.label === "Hook approval")
    return {
      kind: "approval",
      cause: `${name} has not approved the Mash plugin's hooks, so they do not run.`,
      steps: [`Open /hooks in ${name}, trust the Mash hooks, then start a new session.`],
      command: null,
      commandStep: 0,
      deploy: false,
      checks,
    };
  if (first.label === "Connection")
    return {
      kind: "connection",
      cause: `${name} does not have Mash registered on this machine.`,
      steps: ["Run this on the machine:", `Restart ${name}.`],
      command: "mash init --yes --no-index",
      commandStep: 0,
      deploy: false,
      checks,
    };
  return {
    kind: "plugin",
    cause: `The Mash plugin in ${name} does not match the Mash installed on this machine. They have to be the same release.`,
    steps: [
      "Update Mash on the machine.",
      "Reinstall the plugin by running this there:",
      `Restart ${name}.`,
    ],
    command: "mash init --yes --no-index",
    commandStep: 1,
    deploy: true,
    checks,
  };
}
export function setupOptions(machine: string, enabled: boolean) {
  return queryOptions({
    ...stableRead,
    queryKey: ["service-setup", machine],
    enabled: enabled && !!machine,
    queryFn: async ({ signal }) =>
      parseSetup(await get("/api/services/installation", signal, { machine })),
  });
}

/** The build a machine's dashboard runs, read fresh from its setup check. */
export async function setupBuild(machine: string, signal: AbortSignal): Promise<string> {
  return parseSetup(await get("/api/services/installation", signal, { machine })).build;
}
