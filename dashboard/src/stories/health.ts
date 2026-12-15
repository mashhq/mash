// Made-up health for stories: the demo laptop as it checks itself, all well,
// with one thing to do, and with several. Every answer is the wire shape the
// dashboard reads, so a story that reads its own data draws the same states.
import { parseSetup } from "../lib/agentSetup";
import { type Area, healthAreas } from "../lib/health";
import type { Answer } from "../lib/routes";
import { parseMachines } from "../lib/services.svelte";
import { parseStatus } from "../lib/status";
import type { Answers } from "./answers";
import { demoAnswer } from "./fixtures";

type Installation = Answer<"/api/services/installation">;
type Step = Installation["agents"][number]["steps"][number];

const present = (component: Step["component"]): Step => ({
  component,
  state: "present",
  message: `${component} found and readable.`,
  remediation: null,
});
const staleSkill: Step = {
  component: "skill",
  state: "outdated",
  message:
    "Mash plugin 0.4.2 declares a different tool contract from the plugin bundled with this CLI (0.4.0).",
  remediation: "Update the Mash CLI, then restart the agent.",
};
const unregistered: Step = {
  component: "mcp",
  state: "missing",
  message: "Mash is not registered with this agent.",
  remediation: "Run `mash init --yes --no-index`, then restart the agent.",
};

const healthyInstallation = demoAnswer("/api/services/installation");
const oneInstallation: Installation = {
  ...healthyInstallation,
  agents: healthyInstallation.agents.map((agent) =>
    agent.agent === "codex"
      ? { ...agent, steps: [present("mcp"), present("plugin"), staleSkill, present("hooks")] }
      : agent,
  ),
};
const severalInstallation: Installation = {
  build: healthyInstallation.build,
  agents: [
    ...oneInstallation.agents.map((agent) => ({
      ...agent,
      steps: [present("mcp"), present("plugin"), staleSkill, present("hooks")],
    })),
    { agent: "cursor", expected: true, connected: false, steps: [unregistered, present("plugin")] },
    { agent: "opencode", expected: false, connected: false, steps: [] },
  ],
};

const laptop = demoAnswer("/api/services/local");
const severalServices: Answer<"/api/services"> = {
  machines: [
    {
      ...laptop,
      services: laptop.services.map((service) =>
        service.kind === "watcher"
          ? {
              ...service,
              state: "stopped" as const,
              summary: "Stopped",
              actions: ["start" as const],
              control_revision: "story",
            }
          : service,
      ),
    },
    {
      id: "workstation",
      platform: "linux",
      checked_at: laptop.checked_at,
      reachable: false,
      services: [],
      warnings: ["Machine could not be reached"],
    },
    { ...laptop, id: "build-box", services: laptop.services.slice(0, 2) },
  ],
};
const healthyStatus = demoAnswer("/api/status");
const severalStatus: Answer<"/api/status"> = {
  ...healthyStatus,
  rereads: [
    {
      node_id: "laptop",
      here: true,
      sources: 12,
      total: 140,
      agents: { "claude-code": 12 },
      command: "mash index --full",
      summary:
        "12 of this machine's 140 histories were read by an earlier release; read them again to search them fully.",
    },
  ],
};

/** What each state answers, for a story whose components read their own data. */
export const healthAnswers = {
  healthy: {},
  one: { "/api/services/installation": oneInstallation },
  several: {
    "/api/services/installation": severalInstallation,
    "/api/services": severalServices,
    "/api/status": severalStatus,
  },
} satisfies Record<string, Answers>;

const areas = (
  installation: Installation,
  services: Answer<"/api/services">,
  status: Answer<"/api/status">,
): Area[] =>
  healthAreas({
    local: "laptop",
    status: parseStatus(status),
    machines: parseMachines(services),
    setup: parseSetup(installation),
  });
const healthyServices = demoAnswer("/api/services");

/** The overview's health strip in each state. */
export const healthStates = {
  healthy: areas(healthyInstallation, healthyServices, healthyStatus),
  one: areas(oneInstallation, healthyServices, healthyStatus),
  several: areas(severalInstallation, severalServices, severalStatus),
};
/** The agent setup with several things to do, parsed. */
export const severalSetup = parseSetup(severalInstallation);
