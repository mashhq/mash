// Read-only system, setup, and fleet state for the browser demo.
import type { Answer } from "../lib/routes";
import { chats, localMachine } from "./history";
import { demoTimeZone } from "./reflection";

const roots = {
  "claude-code": ["/home/sam/.claude/projects"],
  codex: ["/home/sam/.codex/sessions"],
  cursor: ["/home/sam/.config/Cursor/User/workspaceStorage"],
  copilot: ["/home/sam/.copilot/session-state"],
  opencode: ["/home/sam/.local/share/opencode"],
};
type Rooted = keyof typeof roots;
function perAgent<T>(entry: (paths: string[]) => T): Record<Rooted, T> {
  return {
    "claude-code": entry(roots["claude-code"]),
    codex: entry(roots.codex),
    cursor: entry(roots.cursor),
    copilot: entry(roots.copilot),
    opencode: entry(roots.opencode),
  };
}
export function status(): Answer<"/api/status"> {
  return {
    ready: true,
    server: {
      url: "https://mash.harbor.example",
      node: localMachine,
      group: "harbor",
      state: "ready",
      message: null,
    },
    history: {
      group_id: "harbor",
      nodes: [...new Set(chats.map((chat) => chat.machine))].map((machine) => {
        const source = chats.filter((chat) => chat.machine === machine);
        return {
          node_id: machine,
          instance: "demo",
          revision: 12,
          chats: source.length,
          messages: source.reduce((sum, chat) => sum + chat.messages.length, 0),
          lexical_current: true,
          views_current: true,
          last_synced_at: null,
          last_updated_at: null,
        };
      }),
    },
    uploads: {
      pending_commands: 0,
      pending_sources: 0,
      acknowledged: 12,
      history_revision: 12,
      reread_sources: 0,
    },
    upload_error: null,
    coverage: null,
    watcher: { definition: "/home/sam/.config/systemd/user/mash-watch.service", running: true },
    installation: { attention: 0, unverified: 0, unconfigured: 0, clients: [] },
    configuration: {
      path: "/home/sam/.mash/config.toml",
      loaded: true,
      providers: perAgent((paths) => ({ roots: paths })),
      attachments: { share_files: false, allowed_roots: [] },
      analytics: { time_zone: demoTimeZone },
      home_time_zone: { time_zone: demoTimeZone, source: "configured" },
      index: { since_days: 90 },
      embeddings: { backend: "local" },
      reranking: { backend: "local" },
      qdrant: {
        url: "http://127.0.0.1:6333",
        grpc_url: "http://127.0.0.1:6334",
        api_key_env: null,
        memory: "durable",
        vector_search: { algorithm: "hnsw", ef_runtime: 200 },
      },
      views: {
        build: { embedding_text: "dialogue" },
        query: {
          freshness_warnings: true,
          intent: "related-discussion",
          unit: "chats",
          limit: 20,
          fusion: { rank_constant: 60, lexical_weight: 1, semantic_weight: 1, recency_weight: 50 },
          ranking: "contextual-rerank",
        },
      },
      records: { enabled: true, backfill_since: null },
      redaction: { output: true, publication: true },
      server: {
        group_id: "harbor",
        node_id: localMachine,
        api_url: "https://mash.harbor.example",
        token_env: "MASH_NODE_TOKEN",
      },
    },
  };
}
export function settings(): Answer<"/api/services/settings"> {
  return {
    path: "/home/sam/.mash/config.toml",
    revision: "demo",
    editable: false,
    agents: perAgent((paths) => ({ indexed: true, roots: paths })),
    since_days: 90,
    server: {
      url: "https://mash.harbor.example",
      node: localMachine,
      group: "harbor",
      state: "unchecked",
      message: null,
    },
    memory_capture: true,
    hide_credentials: { output: true, publication: true },
    home_time_zone: { time_zone: demoTimeZone, source: "configured" },
  };
}
/** What a dashboard with no service management reports: this machine's index, nothing to control. */
export function firstRun(): Answer<"/api/services/setup"> {
  return {
    path: "/home/sam/.mash/config.toml",
    revision: "demo",
    configured: true,
    editable: false,
    histories: perAgent((paths) => ({ indexed: true, roots: paths })),
    since_days: 90,
    integrations: [
      { agent: "claude-code", installed: true, connected: true },
      { agent: "codex", installed: true, connected: true },
    ],
    server: {
      url: "https://mash.harbor.example",
      node: localMachine,
      group: "harbor",
      state: "ready",
      message: null,
    },
    connected: true,
    index: { state: "idle" },
  };
}
export function server(now: number): Answer<"/api/server"> {
  const seconds = Math.floor(now / 1000);
  return {
    server: "https://mash.harbor.example",
    group_id: "harbor",
    node_id: localMachine,
    admin_key: false,
    may_change: false,
    status: {
      build: "demo-service",
      group_id: "harbor",
      now: seconds,
      started_at: seconds - 86_400,
      restart_needed: false,
      machines: [...new Set(chats.map((chat) => chat.machine))].map((node) => {
        const history = chats.filter((chat) => chat.machine === node);
        return {
          group_id: "harbor",
          node_id: node,
          state: "configured" as const,
          delete_waiting: false,
          last_seen_at: seconds - 60,
          published: {
            instance: "demo",
            chats: history.length,
            messages: history.reduce((total, chat) => total + chat.messages.length, 0),
            last_synced_at: new Date(now - 60_000).toISOString(),
          },
          search: {
            metadata: "ready" as const,
            lexical: "ready" as const,
            dense: "ready" as const,
          },
        };
      }),
    },
  };
}

export function machine(now: number): Answer<"/api/services/local"> {
  const checked = Math.round(now / 1000);
  // A client uploads history and queries its Mash server. Mostly healthy, as a
  // machine in use is: one agent session still runs the Mash from before the
  // last update, which it drops when that session restarts.
  const process = (
    id: string,
    name: string,
    kind: "watcher" | "server" | "mcp" | "dashboard",
    summary: string,
    pid: number | null = null,
  ) => ({
    id,
    name,
    kind,
    state: "healthy" as const,
    summary,
    checked_at: checked,
    pid,
    actions: [],
    control_note: "Read by this demo; nothing here can be started or stopped.",
    control_revision: null,
    diagnostics: [],
    compatibility: null,
    logs_available: false,
  });
  return {
    id: localMachine,
    platform: "linux",
    checked_at: checked,
    reachable: true,
    warnings: [
      "Process inventory covers registered MCP and watcher processes for this configuration.",
    ],
    services: [
      process("watcher-leadership", "Index watcher", "watcher", "Running · watching this index"),
      process("server", "Mash server", "server", "Connected"),
      process("runtime-48211", "Mash MCP · PID 48211", "mcp", "Running · current build", 48211),
      {
        ...process(
          "runtime-47102",
          "Mash MCP · PID 47102",
          "mcp",
          "Running · older build; reconnect Mash in the agent to update",
          47102,
        ),
        state: "degraded" as const,
        control_note:
          "The agent owns this stdio process. Reconnect Mash from that agent to use an upgraded binary.",
      },
      process("dashboard", "Dashboard", "dashboard", "Running · serving this request", 48090),
    ],
  };
}

// The fleet manager is shown as a controller would see it: every machine in
// the history is a target and a few runs have finished. Starting one is a
// change, which the demo refuses like any other.
const fleetMachines = [...new Set(chats.map((chat) => chat.machine))].sort();
const fleetRevision = "demo";
const fleetActions = [
  "status",
  "preflight",
  "deploy",
  "sync",
  "watch-start",
  "watch-stop",
  "watch-status",
  "watch-logs",
] as const;
export function fleet(): Answer<"/api/services/fleet"> {
  return {
    enabled: true,
    revision: fleetRevision,
    actions: fleetActions.map((action) => ({ action, targets: fleetMachines })),
    services: [],
    dashboard_restarts: [],
  };
}
export function fleetJobs(_: URLSearchParams, now: number): Answer<"/api/services/fleet/jobs"> {
  const seconds = Math.round(now / 1000);
  const finished = (
    id: string,
    action: (typeof fleetActions)[number],
    hoursAgo: number,
    took: number,
  ) => ({
    request: { id, action, targets: fleetMachines, revision: fleetRevision },
    requested_at: seconds - hoursAgo * 3600,
    completed_at: seconds - hoursAgo * 3600 + took,
    outcome: "succeeded" as const,
    targets: fleetMachines.map((machine) => ({
      id: machine,
      state: "succeeded" as const,
      detail: null,
    })),
  });
  return [
    finished("demo-status", "status", 3, 9),
    finished("demo-sync", "sync", 26, 148),
    finished("demo-deploy", "deploy", 50, 412),
  ];
}
