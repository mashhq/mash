import { queryOptions } from "@tanstack/svelte-query";
import { stableRead } from "./queries";
import type { Answer, Changed, ReadPath, Sent, Wire, WritePath } from "./routes";
import { send } from "./transport";

export type ServiceState = "healthy" | "degraded" | "stopped" | "failed" | "unknown";
export type ServiceAction = "start" | "stop" | "restart";
export interface Service {
  id: string;
  name: string;
  kind: "qdrant" | "watcher" | "mcp" | "server" | "dashboard";
  state: ServiceState;
  summary: string;
  checked_at: number;
  pid: number | null;
  actions: ServiceAction[];
  control_note: string;
  diagnostics: { label: string; value: string }[];
  logs_available: boolean;
  control_revision: string | null;
  compatibility: {
    running_build: string;
    observer_build: string;
    state: ServiceState;
    blocked: string;
    next_step: string;
  } | null;
}
export interface Machine {
  id: string;
  platform: string;
  checked_at: number;
  reachable: boolean;
  services: Service[];
  warnings: string[];
}
export interface Operation {
  request: {
    machine: string;
    service: string;
    action: ServiceAction | "reinstall_plugin";
    request_id: string;
    control_revision: string;
  };
  requested_at: number;
  completed_at: number | null;
  outcome: "pending" | "succeeded" | "failed" | "unknown";
  message: string;
}

function service(row: Wire["Service"]): Service {
  return {
    ...row,
    // A plugin reinstall is a machine's action, never one a service offers.
    actions: row.actions.filter((action): action is ServiceAction => action !== "reinstall_plugin"),
    pid: row.pid ?? null,
    control_revision: row.control_revision ?? null,
    compatibility: row.compatibility
      ? {
          ...row.compatibility,
        }
      : null,
  };
}
export function parseMachines(body: Answer<"/api/services">): Machine[] {
  return body.machines.map((row) => ({ ...row, services: row.services.map(service) }));
}
function operation(row: Wire["ServiceOperation"]): Operation {
  return { ...row, completed_at: row.completed_at ?? null };
}

async function call(
  path: string,
  signal: AbortSignal | undefined,
  body?: unknown,
): Promise<unknown> {
  const response = await send(path, {
    method: body === undefined ? "GET" : "POST",
    cache: "no-store",
    ...(body === undefined ? {} : { headers: { "Content-Type": "application/json" } }),
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
    signal: AbortSignal.any([...(signal ? [signal] : []), AbortSignal.timeout(90_000)]),
  });
  if (!response.ok) {
    let message =
      response.status === 401
        ? "Services refused this request. Remove token_env from this dashboard's services configuration."
        : "Service request failed. Check status before repeating an action.";
    try {
      message = ((await response.json()) as Wire["Failure"]).error.message;
    } catch {
      /* Preserve useful fallback for non-JSON failures. */
    }
    throw new Error(message);
  }
  return response.json();
}
/** Reads a service route. The answer's type is the contract's for that route. */
export async function get<P extends ReadPath>(
  path: P,
  signal?: AbortSignal,
  params?: Record<string, string>,
): Promise<Answer<P>> {
  const query = params ? `?${new URLSearchParams(params)}` : "";
  return (await call(`${path}${query}`, signal)) as Answer<P>;
}
/** Sends a change to a service route, typed by the contract both ways. */
export async function post<P extends WritePath>(path: P, body: Sent<P>): Promise<Changed<P>> {
  return (await call(path, undefined, body)) as Changed<P>;
}

export const serviceAccessOptions = queryOptions({
  ...stableRead,
  queryKey: ["service-access"],
  queryFn: async ({ signal }) => {
    const row = await get("/api/services/access", signal);
    return { localNode: row.local_node };
  },
});
/** What fleet control this dashboard offers, once service access is known. */
export function fleetCatalogOptions(enabled: boolean) {
  return queryOptions({
    ...stableRead,
    queryKey: ["fleet-catalog"],
    enabled,
    queryFn: ({ signal }) => fleetCatalog(signal),
  });
}
export function serviceOptions(enabled: boolean) {
  return queryOptions({
    ...stableRead,
    queryKey: ["services"],
    enabled,
    queryFn: async ({ signal }) => parseMachines(await get("/api/services", signal)),
  });
}
export function servicesHref(machine = "", service = ""): string {
  return `#/services?${new URLSearchParams({ ...(machine ? { machine } : {}), ...(service ? { service } : {}) })}`;
}
/** A row worth showing that is not a fault of the machine: an agent's own Mash
 * session that predates the installed build (the agent reconnects it), or the
 * opt-in watcher not running where nothing supervises one. */
export function incidental(service: Service): boolean {
  return (
    (service.kind === "mcp" && service.state === "degraded") ||
    (service.id === "watcher-leadership" && service.state === "stopped")
  );
}
export function machineState(machine: Machine): ServiceState {
  if (!machine.reachable || machine.services.length === 0) return "unknown";
  const services = machine.services.filter((service) => !incidental(service));
  for (const state of ["failed", "unknown", "degraded", "stopped"] as const)
    if (services.some((s) => s.state === state)) return state;
  return "healthy";
}
/** Something on a machine that is not healthy, with what to do about it. */
export interface Problem {
  machine: Machine;
  /** Absent when the machine itself could not be reached. */
  service: Service | null;
  fix: string;
  /** The controls that could put it right; stopping never does. */
  actions: ServiceAction[];
}
function remedy(service: Service, actions: readonly ServiceAction[]): string {
  if (service.compatibility?.next_step) return service.compatibility.next_step;
  if (actions.includes("start")) return "Start it to bring it back.";
  if (actions.includes("restart")) return "Restart it, then check again.";
  if (service.kind === "mcp") return "Reconnect Mash in the agent that owns this session.";
  return service.control_note || "Open it for the details of the last check.";
}
/** Everything counted against these machines, in order: what a reader works
 * through to get a machine back to healthy. */
export function problems(machines: readonly Machine[]): Problem[] {
  return machines.flatMap((machine): Problem[] => {
    if (!machine.reachable)
      return [
        {
          machine,
          service: null,
          fix: "It may be asleep or off the network. Wake it, then check again; it cannot be managed from here until it answers.",
          actions: [],
        },
      ];
    return machine.services
      .filter((service) => service.state !== "healthy" && !incidental(service))
      .map((service) => {
        const actions = service.actions.filter((action) => action !== "stop");
        return { machine, service, fix: remedy(service, actions), actions };
      });
  });
}
export const stateLabel: Record<ServiceState, string> = {
  healthy: "Healthy",
  degraded: "Needs attention",
  stopped: "Stopped",
  failed: "Action needed",
  unknown: "Unknown",
};
export const checkedTime = (timestamp: number): string =>
  new Date(timestamp * 1000).toLocaleString();
export async function serviceLog(
  machine: string,
  service: string,
  signal: AbortSignal,
): Promise<string> {
  return (await get("/api/services/log", signal, { machine, service })).text;
}
export async function serviceHistory(machine: string, signal: AbortSignal): Promise<Operation[]> {
  return (await get("/api/services/operations", signal, { machine })).map(operation);
}
export async function serviceAction(
  machine: string,
  service: string,
  action: ServiceAction,
  controlRevision: string,
): Promise<Operation> {
  return operation(
    await post("/api/services/action", {
      machine,
      service,
      action,
      control_revision: controlRevision,
      request_id: serviceRequestId(),
    }),
  );
}

/** The service action route's target for a reinstall: every agent's plugin on the machine. */
const pluginTarget = "agent-plugins";
/**
 * Starts `mash init --yes --no-index` on a machine, through the same route,
 * token and forwarding as a service action. It answers at once; the run's
 * outcome appears in that machine's service history under `requestId`.
 */
export async function reinstallPlugin(
  machine: string,
  build: string,
  requestId: string,
): Promise<Operation> {
  return operation(
    await post("/api/services/action", {
      machine,
      service: pluginTarget,
      action: "reinstall_plugin",
      control_revision: build,
      request_id: requestId,
    }),
  );
}

/** getRandomValues also works on private HTTP dashboards without a secure context. */
export function serviceRequestId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = ((bytes[6] ?? 0) & 15) | 64;
  bytes[8] = ((bytes[8] ?? 0) & 63) | 128;
  const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

export type FleetAction = Wire["FleetAction"];
export interface FleetRequest {
  id: string;
  action: FleetAction;
  targets: string[];
  revision: string;
}
export const fleetActionLabel: Record<FleetAction, string> = {
  status: "Check machines",
  preflight: "Check deployment readiness",
  deploy: "Deploy Mash",
  sync: "Upload histories",
  "replay-views": "Rebuild search index",
  "watch-start": "Set up and start watchers",
  "watch-stop": "Stop watchers",
  "watch-status": "Check watchers",
  "watch-logs": "Collect watcher logs",
};
export function parseFleetCatalog(row: Answer<"/api/services/fleet">) {
  const revision = row.revision ?? null;
  if (row.enabled && !revision) throw new Error("Fleet configuration revision is missing.");
  // `services` are targets that are a Mash server on a machine; every other target is a machine.
  return {
    enabled: row.enabled,
    revision,
    actions: row.actions,
    services: row.services,
    // Machines whose dashboard a deploy restarts on the release it installs.
    dashboardRestarts: row.dashboard_restarts,
  };
}
export type FleetJob = ReturnType<typeof parseFleetJob>;
export function parseFleetJob(row: Wire["Job"]) {
  return {
    request: row.request satisfies FleetRequest,
    requested_at: row.requested_at,
    completed_at: row.completed_at ?? null,
    outcome: row.outcome,
    targets: row.targets.map((target) => ({
      id: target.id,
      state: target.state,
      detail: target.detail ?? null,
      progress: target.progress
        ? { progress: target.progress.progress, total: target.progress.total ?? null }
        : null,
    })),
  };
}
async function fleetCatalog(signal: AbortSignal) {
  return parseFleetCatalog(await get("/api/services/fleet", signal));
}
export async function fleetHistory(signal: AbortSignal) {
  return (await get("/api/services/fleet/jobs", signal)).map(parseFleetJob);
}
export async function submitFleetJob(submitted: FleetRequest) {
  return parseFleetJob(await post("/api/services/fleet/jobs", submitted));
}
