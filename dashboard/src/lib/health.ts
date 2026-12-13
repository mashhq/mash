// Mash's health in the fewest words: one line per area, a card only for what
// needs doing, each with the one fix, and the same fact never said twice.
// Expected states that nothing here can change (an approval only the agent can
// verify, a watcher nobody asked for, a single machine) are quiet, not
// warnings. Everything this leaves out stays behind each area's Details.
import { type AgentSetup, type Setup, type SetupFix, setupFix } from "./agentSetup";
import { agentInfo } from "./agents";
import { incidental, type Machine, type Problem, problems, servicesHref } from "./services.svelte";
import type { Status } from "./status";
import type { Tone } from "./tone";

/** The one thing to do about an issue. */
export type Fix =
  | { kind: "command"; command: string; after: string | null }
  | { kind: "step"; text: string }
  | { kind: "link"; href: string; label: string }
  /** The dashboard can update Mash and reinstall the plugins on the machine. */
  | { kind: "plugin"; machine: string; build: string; agents: string; byHand: SetupFix }
  /** A service the machine's supervisor can start or restart. */
  | { kind: "service"; problem: Problem };

export interface Issue {
  id: string;
  tone: "warn" | "bad";
  /** What is wrong, in one plain sentence. */
  text: string;
  fix: Fix;
}

type AreaKey = "agents" | "service" | "watcher" | "search" | "machines";
export interface Area {
  key: AreaKey;
  label: string;
  href: string;
  tone: Tone;
  /** The area in a few words: what works, or that it was not checked. */
  text: string;
  /** Worth knowing, needing nothing: said quietly under the line. */
  notes: string[];
  issues: Issue[];
}

/** "a", "a and b", "a, b and c". */
export function joined(names: readonly string[]): string {
  if (names.length < 2) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;
}
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

/**
 * An agent setup's issues, one per remedy: three agents whose plugin does not
 * match the installed Mash are one issue with one fix, not three.
 */
export function agentIssues(setup: Setup, machine: string): Issue[] {
  const fixes = setup.agents.flatMap((agent) => {
    const fix = setupFix(agent, agentInfo(agent.agent).name);
    return fix ? [{ name: agentInfo(agent.agent).name, fix }] : [];
  });
  const of = (kind: SetupFix["kind"]) => fixes.filter((entry) => entry.fix.kind === kind);
  const issues: Issue[] = [];
  const unconnected = of("connection").map((entry) => entry.name);
  if (unconnected.length)
    issues.push({
      id: `agents/${machine}/connection`,
      tone: "warn",
      text: `${joined(unconnected)} ${plural(unconnected.length, "is", "are")} not connected to Mash on ${machine}.`,
      fix: {
        kind: "command",
        command: "mash init --yes --no-index",
        after: `Run it on ${machine}, then restart ${joined(unconnected)}.`,
      },
    });
  const stale = of("plugin");
  const first = stale[0];
  const names = joined(stale.map((entry) => entry.name));
  if (first)
    issues.push({
      id: `agents/${machine}/plugin`,
      tone: "warn",
      text: `The Mash plugin in ${names} does not match the Mash installed on ${machine}.`,
      fix: { kind: "plugin", machine, build: setup.build, agents: names, byHand: first.fix },
    });
  const unapproved = of("approval").map((entry) => entry.name);
  if (unapproved.length)
    issues.push({
      id: `agents/${machine}/approval`,
      tone: "warn",
      text: `${joined(unapproved)} ${plural(unapproved.length, "has", "have")} not approved the Mash hooks, so they do not run.`,
      fix: {
        kind: "step",
        text: `Open /hooks in ${joined(unapproved)}, trust the Mash hooks, then start a new session.`,
      },
    });
  return issues;
}

/** Agents set up on the machine with nothing to do. */
export function readyAgents(setup: Setup): AgentSetup[] {
  return setup.agents.filter(
    (agent) => agent.expected && !setupFix(agent, agentInfo(agent.agent).name),
  );
}

/** Agent sessions still running an older Mash, said once however many there are. */
export function olderSessions(machine: Machine): string | null {
  const count = machine.services.filter(
    (service) => service.kind === "mcp" && incidental(service),
  ).length;
  if (!count) return null;
  return count === 1
    ? "1 agent session still uses an older Mash; it updates when that session restarts."
    : `${count} agent sessions still use an older Mash; they update when those sessions restart.`;
}

/**
 * Machines that did not answer, then each machine's services that need
 * something, merged where the cause and the remedy are the same. A service
 * the supervisor can start or restart keeps an issue of its own, for its button.
 */
export function serviceIssues(machines: readonly Machine[]): Issue[] {
  const all = problems(machines);
  const away = all.filter((problem) => !problem.service).map((problem) => problem.machine.id);
  const issues: Issue[] = away.length
    ? [
        {
          id: "machines/away",
          tone: "warn",
          text: `${joined(away)} could not be reached.`,
          fix: {
            kind: "step",
            text: `${plural(away.length, "It", "They")} may be asleep or off the network. Wake ${plural(away.length, "it", "them")}, then check again.`,
          },
        },
      ]
    : [];
  const merged = new Map<string, { problems: Problem[] }>();
  for (const problem of all) {
    const service = problem.service;
    if (!service) continue;
    if (problem.actions.length) {
      issues.push({
        id: `service/${problem.machine.id}/${service.id}`,
        tone: service.state === "failed" ? "bad" : "warn",
        text: `${service.name} on ${problem.machine.id}: ${service.summary}.`,
        fix: { kind: "service", problem },
      });
      continue;
    }
    const key = [problem.machine.id, service.summary, problem.fix].join("\n");
    merged.set(key, { problems: [...(merged.get(key)?.problems ?? []), problem] });
  }
  for (const [key, group] of merged) {
    const head = group.problems[0];
    if (!head?.service) continue;
    const names = group.problems.map((problem) => problem.service?.name ?? "");
    issues.push({
      id: `service/${key}`,
      tone: group.problems.some((problem) => problem.service?.state === "failed") ? "bad" : "warn",
      text: `${joined(names)} on ${head.machine.id}: ${head.service.summary}.`,
      fix: { kind: "step", text: head.fix },
    });
  }
  return issues.sort((a, b) => Number(b.tone === "bad") - Number(a.tone === "bad"));
}

/** What the overview's health strip is drawn from; any part may be unknown. */
export interface HealthInput {
  local: string;
  status?: Status | undefined;
  machines?: readonly Machine[] | undefined;
  setup?: Setup | undefined;
}

/** A server address's host, or the address as given when it is not a URL. */
function host(url: string): string {
  return URL.canParse(url) ? new URL(url).host : url;
}

const toneOf = (issues: readonly Issue[], otherwise: Tone): Tone =>
  issues.some((issue) => issue.tone === "bad") ? "bad" : issues.length ? "warn" : otherwise;

function agentsArea({ local, setup, machines }: HealthInput): Area {
  const machine = machines?.find((entry) => entry.id === local);
  const older = machine ? olderSessions(machine) : null;
  const area = { key: "agents", label: "Agents", href: "#/agents" } as const;
  if (!setup) return { ...area, tone: "unknown", text: "Not checked here", notes: [], issues: [] };
  const issues = agentIssues(setup, local);
  const ready = readyAgents(setup).map((agent) => agentInfo(agent.agent).name);
  return {
    ...area,
    tone: toneOf(issues, ready.length ? "ok" : "idle"),
    text: ready.length ? `${joined(ready)} ready` : issues.length ? "" : "None set up here",
    notes: older ? [older] : [],
    issues,
  };
}

function serviceArea({ local, status, machines }: HealthInput): Area {
  const area = { key: "service", label: "Service", href: servicesHref(local) } as const;
  const machine = machines?.find((entry) => entry.id === local);
  const own = machine
    ? [{ ...machine, services: machine.services.filter((s) => s.kind !== "watcher") }]
    : [];
  const issues = serviceIssues(own.filter((entry) => entry.reachable));
  const server = status?.server;
  const checked = machine?.services.some((service) => service.kind === "server") ?? false;
  if (server?.state === "unavailable" && !checked)
    issues.push({
      id: "service/server",
      tone: "warn",
      text: `The Mash server at ${server.url} did not answer.`,
      fix: {
        kind: "step",
        text: server.message ?? "Check that it is running and that this machine is online.",
      },
    });
  if (!machine && !server)
    return { ...area, tone: "unknown", text: "Not checked here", notes: [], issues };
  const text = server?.state === "ready" ? `Connected to ${host(server.url)}` : "Running";
  return {
    ...area,
    tone: toneOf(issues, "ok"),
    text: issues.length ? "" : text,
    notes: [],
    issues,
  };
}

function watcherArea({ local, status, machines }: HealthInput): Area {
  const area = { key: "watcher", label: "Watcher", href: servicesHref(local) } as const;
  const machine = machines?.find((entry) => entry.id === local);
  const watchers = machine?.services.filter((service) => service.kind === "watcher") ?? [];
  const issues = machine?.reachable ? serviceIssues([{ ...machine, services: watchers }]) : [];
  const off = {
    tone: "idle" as Tone,
    text: "Off",
    notes: ["Optional: mash index --watch indexes new chats as they appear."],
  };
  const leader = watchers.find((service) => service.id === "watcher-leadership");
  if (!machine || !leader) {
    if (issues.length) return { ...area, tone: toneOf(issues, "ok"), text: "", notes: [], issues };
    if (!status) return { ...area, tone: "unknown", text: "Not checked here", notes: [], issues };
    return status.watching
      ? { ...area, tone: toneOf(issues, "ok"), text: "Running", notes: [], issues }
      : { ...area, ...off, issues };
  }
  if (leader.state === "stopped" && !issues.length) return { ...area, ...off, issues };
  if (leader.state === "unknown" && !issues.length)
    return { ...area, tone: "unknown", text: "Could not be checked", notes: [], issues };
  return {
    ...area,
    tone: toneOf(issues, "ok"),
    text: issues.length ? "" : "Running",
    notes: [],
    issues,
  };
}

function searchArea({ status }: HealthInput): Area {
  const area = { key: "search", label: "Search", href: "#/settings" } as const;
  if (!status) return { ...area, tone: "unknown", text: "Not checked", notes: [], issues: [] };
  const issues: Issue[] = [];
  if (!status.configuration.loaded)
    issues.push({
      id: "search/setup",
      tone: "warn",
      text: "Mash is not set up on this machine yet.",
      fix: { kind: "link", href: "#/setup", label: "Set it up" },
    });
  else if (!status.ready)
    issues.push({
      id: "search/ready",
      tone: "bad",
      text: "Search is not ready on this machine.",
      fix: {
        kind: "command",
        command: "mash doctor",
        after: "It names what is wrong and the repair.",
      },
    });
  for (const reread of status.rereads)
    issues.push({
      id: `search/reread/${reread.summary}`,
      tone: "warn",
      text: reread.summary,
      fix: { kind: "command", command: reread.command, after: null },
    });
  if (status.uploadError)
    issues.push({
      id: "search/uploads",
      tone: "warn",
      text: `Uploads to the Mash server could not be checked: ${status.uploadError}`,
      fix: {
        kind: "command",
        command: "mash doctor",
        after: "It names what is wrong and the repair.",
      },
    });
  const waiting = status.uploads?.pending_sources ?? 0;
  for (const report of status.exporters ?? []) {
    if (report.rejected)
      issues.push({
        id: `search/exporter/${report.exporter}`,
        tone: "warn",
        text: `${report.exporter}: ${report.rejected} exported history files were rejected.`,
        fix: { kind: "link", href: "#/agents", label: "See exporter problems" },
      });
  }
  if (status.exporterError)
    issues.push({
      id: "search/exporter-reports",
      tone: "warn",
      text: `Exporter reports could not be read: ${status.exporterError}`,
      fix: { kind: "link", href: "#/agents", label: "See exporters" },
    });
  const notes = waiting
    ? [`${waiting.toLocaleString()} ${plural(waiting, "history", "histories")} waiting to upload.`]
    : [];
  // How many chats there are is the overview's first line; this one says only whether search works.
  return { ...area, tone: toneOf(issues, "ok"), text: issues.length ? "" : "Ready", notes, issues };
}

function machinesArea({ local, machines, status }: HealthInput): Area {
  const area = { key: "machines", label: "Machines", href: "#/machines" } as const;
  if (!machines)
    return { ...area, tone: "unknown", text: "Not checked here", notes: [], issues: [] };
  const others = machines.filter((machine) => machine.id !== local);
  // Machines this dashboard does not manage are not checked from here: only
  // how many share the history is known.
  const sharing = status?.machines.length ?? 0;
  if (!others.length) {
    const text = sharing > 1 ? `${sharing} share your history` : "This machine only";
    return { ...area, tone: "idle", text, notes: [], issues: [] };
  }
  const issues = serviceIssues(others.filter((machine) => !machine.reachable));
  const answering = machines.filter((machine) => machine.reachable).length;
  return {
    ...area,
    tone: toneOf(issues, "ok"),
    text: issues.length ? "" : `All ${answering} answering`,
    notes: [],
    issues,
  };
}

const rank: Partial<Record<Tone, number>> = { bad: 0, warn: 1 };
/** The overview's areas, those needing something first. */
export function healthAreas(input: HealthInput): Area[] {
  const areas = [
    agentsArea(input),
    serviceArea(input),
    watcherArea(input),
    searchArea(input),
    machinesArea(input),
  ];
  return areas
    .map((area, order) => ({ area, order }))
    .sort((a, b) => (rank[a.area.tone] ?? 2) - (rank[b.area.tone] ?? 2) || a.order - b.order)
    .map(({ area }) => area);
}
