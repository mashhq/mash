// The Mash server as this dashboard sees it, managing its machines with the
// admin key saved on this machine, and connecting after approval.
import { agoLabel } from "./browse";
import type { components } from "./contract";
import { send } from "./transport";

type Schemas = components["schemas"];
export type ServerView = Schemas["ServerView"];
export type Machine = Schemas["SharedMachine"];
export type Connection = Schemas["MachineConnectionRequest"];

/** The server's release and protocol, and whether it serves this machine. */
export function releaseLine(service: Schemas["ServiceRelease"]): string {
  const release = service.version ? `Mash ${service.version}, ` : "";
  const verdict = {
    compatible: "serves this machine",
    "upgrade-service": "older than this machine: upgrade the server first",
    "upgrade-client": "no longer serves this machine: upgrade Mash here",
  }[service.compatibility];
  return `${release}protocol ${service.protocol} · ${verdict}`;
}

async function post<T>(path: string, body: unknown, signal?: AbortSignal): Promise<T> {
  const response = await send(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
    cache: "no-store",
    signal: signal ?? null,
  });
  if (!response.ok) {
    let detail = `Mash couldn’t do that (${response.status}).`;
    try {
      const failure = (await response.json()) as { error?: { message?: unknown } };
      if (typeof failure.error?.message === "string") detail = failure.error.message;
    } catch {
      /* A failure without a JSON body keeps the fallback. */
    }
    throw new Error(detail);
  }
  return (await response.json()) as T;
}

export function requestConnection(
  address: string,
  nodeId: string,
  signal: AbortSignal,
): Promise<Connection> {
  return post<Connection>("/api/server/connection/request", { address, node_id: nodeId }, signal);
}

export function checkConnection(
  request_id: string,
  signal: AbortSignal,
): Promise<Schemas["MachineConnectionState"]> {
  return post<Schemas["MachineConnectionState"]>(
    "/api/server/connection/status",
    { request_id },
    signal,
  );
}

export async function approveConnection(
  code: string,
  group: string,
  replace: boolean,
): Promise<void> {
  await post("/api/server/admin/connections/approve", { code, group_id: group, replace });
}

/** Save an admin key once the server accepts it, or forget the saved one. */
export function setAdminKey(key: string | null): Promise<{ admin_key: boolean }> {
  return post("/api/server/admin/key", key === null ? {} : { key: key.trim() });
}

export type Change = "remove" | "delete";

/** Change one machine with the saved admin key. */
export async function changeMachine(
  change: Change,
  groupId: string,
  nodeId: string,
  confirm?: string,
): Promise<void> {
  await post("/api/server/admin/change", {
    change,
    group_id: groupId,
    node_id: nodeId,
    ...(confirm === undefined ? {} : { confirm }),
  });
}

/** Words for how a machine stands with the server. */
export function machineState(machine: Machine, now: number): string {
  switch (machine.state) {
    case "configured":
      return "set in the server's configuration";
    case "waiting": {
      const minutes = Math.max(1, Math.ceil((machine.expires_at - now) / 60));
      return `waiting to connect · expires in ${minutes} min`;
    }
    case "expired":
      return "connection expired";
    case "joined":
      return machine.published ? "joined" : "joined · waiting for first upload";
    case "removed":
      return machine.delete_requested || machine.delete_waiting
        ? "removed · deleting its history"
        : "removed · what it uploaded stays";
  }
}

/** When a machine last uploaded, in words. */
/** A machine of the group in one short line: its standing only when it is
 * unusual, then what it uploaded and how long ago. The exact time goes in
 * `title`. */
export function machineLine(machine: Machine, now: number): { text: string; title?: string } {
  const at = machine.published?.last_synced_at;
  const usual = machine.state === "configured" || (machine.state === "joined" && at);
  const parts = usual ? [] : [machineState(machine, now)];
  if (!at || !machine.published) return { text: [...parts, lastPublish(machine)].join(" · ") };
  parts.push(
    `${machine.published.chats.toLocaleString()} chats`,
    `uploaded ${agoLabel(Date.parse(at), now * 1000)}`,
  );
  return { text: parts.join(" · "), title: new Date(at).toLocaleString() };
}

export function lastPublish(machine: Machine): string {
  const at = machine.published?.last_synced_at;
  if (!at)
    return machine.receiving
      ? `receiving ${machine.receiving.covered} of ${machine.receiving.total} chats`
      : "nothing uploaded yet";
  return `${machine.published?.chats.toLocaleString()} chats · last uploaded ${new Date(at).toLocaleString()}`;
}
