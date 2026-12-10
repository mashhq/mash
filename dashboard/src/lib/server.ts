// The Mash server as this dashboard sees it, managing its machines with the
// admin key saved on this machine, and joining one with a join string. Join
// strings and admin keys travel only in request bodies and are never kept in
// the page beyond the form that holds them.
import { agoLabel } from "./browse";
import type { components } from "./contract";
import { send } from "./transport";

type Schemas = components["schemas"];
export type ServerView = Schemas["ServerView"];
export type Machine = Schemas["SharedMachine"];
export type JoinView = Schemas["JoinAnswerView"];
export type NewJoin = Schemas["JoinAnswer"];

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

async function post<T>(path: string, body: unknown): Promise<T> {
  const response = await send(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
    cache: "no-store",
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

/** Check a join string, then save the connection when confirmed. */
export function joinServer(join: string, apply: boolean): Promise<JoinView> {
  return post<JoinView>("/api/server/join", { join: join.trim(), apply });
}

/** Why the server refused a join string, by the status it answered with. */
export const joinRefusals: Readonly<Record<string, string>> = {
  expired:
    "This join string has expired: each one works for 24 hours. Ask for a new one on the machine that runs the server.",
  used: "This join string was already used: each one works once, on one computer. Ask for a new one.",
  revoked:
    "The server’s operator replaced this join string or removed its machine. Ask for a new one.",
  unknown:
    "The server did not make this join string, or the machine it was for was deleted. Ask for a new one.",
};

/** Save an admin key once the server accepts it, or forget the saved one. */
export function setAdminKey(key: string | null): Promise<{ admin_key: boolean }> {
  return post("/api/server/admin/key", key === null ? {} : { key: key.trim() });
}

export type Change = "add" | "replace" | "remove" | "delete";

/** Change one machine with the saved admin key; a new join string for add and replace. */
export async function changeMachine(
  change: Change,
  groupId: string,
  nodeId: string,
  confirm?: string,
): Promise<NewJoin | null> {
  const answer = await post<{ join?: NewJoin | null }>("/api/server/admin/change", {
    change,
    group_id: groupId,
    node_id: nodeId,
    ...(confirm === undefined ? {} : { confirm }),
  });
  return answer.join ?? null;
}

/** Words for how a machine stands with the server. */
export function machineState(machine: Machine, now: number): string {
  switch (machine.state) {
    case "configured":
      return "set in the server's configuration";
    case "waiting": {
      const hours = Math.max(0, Math.round((machine.expires_at - now) / 3600));
      return `waiting to join · its join string works for ${hours} more hour${hours === 1 ? "" : "s"}`;
    }
    case "expired":
      return "never joined · its join string expired";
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
