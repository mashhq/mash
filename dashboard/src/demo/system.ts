// Read-only system, setup, and fleet state for the browser demo.
import type { Answer } from "../lib/routes";
import { chats, localMachine } from "./history";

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
  const local = chats.filter((chat) => chat.machine === localMachine);
  const count = local.reduce((sum, chat) => sum + chat.messages.length, 0);
  return {
    ready: true,
    local_qdrant: { url: "http://127.0.0.1:6333", state: "reachable" },
    chats: local.length,
    messages: count,
    searchable_messages: count,
    models_installed: true,
    realized_mode: "hybrid",
    database_path: "/home/sam/.mash/mash.sqlite",
    recommended_action: null,
    embeddings: count,
    stored_embeddings: count,
    query_models: "available",
    semantic_support: true,
    installation: { attention: 0, unverified: 0, unconfigured: 0, clients: [] },
    local_artifacts: { metadata: "ready", lexical: "ready", dense: "ready" },
    lexical: null,
    views: null,
    configuration: {
      path: "/home/sam/.mash/config.toml",
      loaded: true,
      providers: perAgent((paths) => ({ roots: paths })),
      attachments: { share_files: false, allowed_roots: [] },
      analytics: { executable: "mash-insights" },
      index: { since_days: 90, destination: "both" },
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
      shared: {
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
    destination: "both",
    shared: true,
    unshared: [],
    memory_capture: true,
    hide_credentials: { output: true, publication: true },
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
    shared: true,
    integrations: [
      { agent: "claude-code", installed: true, connected: true },
      { agent: "codex", installed: true, connected: true },
    ],
    qdrant: { url: "http://127.0.0.1:6333", state: "reachable", reachable: true, message: null },
    models_installed: true,
    index: { state: "idle" },
  };
}
export function machine(now: number): Answer<"/api/services/local"> {
  const checked = Math.round(now / 1000);
  // A typical install: a watcher indexing, local search, and one agent connected.
  const process = (
    id: string,
    name: string,
    kind: "watcher" | "qdrant" | "mcp",
    summary: string,
  ) => ({
    id,
    name,
    kind,
    state: "healthy" as const,
    summary,
    checked_at: checked,
    pid: null,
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
    warnings: [],
    services: [
      process("watcher-leadership", "Index watcher", "watcher", "Running · watching this index"),
      process("qdrant", "Local search", "qdrant", "Running · ready"),
      process("runtime-1", "Mash MCP", "mcp", "Connected"),
      {
        id: "sqlite",
        name: "SQLite index",
        kind: "sqlite",
        state: "healthy",
        summary: "Readable · compatible",
        checked_at: checked,
        pid: null,
        actions: [],
        control_note: "SQLite is a file, not a process. Checks do not change or migrate it.",
        control_revision: null,
        diagnostics: [{ label: "Read check", value: "Opened read-only." }],
        compatibility: null,
        logs_available: false,
      },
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
  "local-views",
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
