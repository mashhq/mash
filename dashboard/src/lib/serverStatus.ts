// What the Mash server reports about its group, read once and used by the
// services map's connected machines and the viewing switcher's machine rows.
//
// Everything here comes from the server's own status report, read with this
// machine's token (`/api/server`). When the report is missing, or lacks
// a field, the caller says "not reported"; nothing here guesses at health.
import { queryOptions } from "@tanstack/svelte-query";
import { read } from "./api";
import type { ServerView, Machine as SharedMachine } from "./server";

/** The same query the Machines page's server card reads. */
export const serverViewOptions = queryOptions({
  queryKey: ["server"],
  queryFn: ({ signal }) => read("/api/server", new URLSearchParams(), signal),
  staleTime: 60_000,
  retry: false,
  refetchOnWindowFocus: false,
});

/** A machine whose last publish is older than this is shown as stale. */
export const STALE_AFTER_SECONDS = 2 * 24 * 3600;

/** One machine as the Mash server reports it. */
export interface ServerMachine {
  readonly id: string;
  /** "joined", "waiting to join" and so on, in words. */
  readonly standing: string;
  /** Seconds since 1970 by the server's clock; null when it never published. */
  readonly publishedAt: number | null;
  readonly chats: number | null;
  /** Its first upload is still arriving. */
  readonly receiving: { covered: number; total: number } | null;
  /** It last uploaded longer ago than `STALE_AFTER_SECONDS`. */
  readonly stale: boolean;
  /** It was removed from the group. */
  readonly removed: boolean;
  /** How far the server's search documents for it have caught up, as the
   * server reports it; null when it never uploaded or wasn't reported. */
  readonly search: MachineSearch | null;
  /** When its watcher last checked in, in seconds since 1970 by the server's
   * clock; null when it has not since the server started. */
  readonly lastSeenAt: number | null;
  /** The system it said it runs when it last checked in. */
  readonly os: Os | null;
}

/** An operating system Mash runs on. */
export type Os = "macos" | "linux" | "windows";

/** "missing", "stale" or "ready" for words and for meaning; meaning is null
 * when the server doesn't search by meaning. */
interface MachineSearch {
  readonly words: Readiness;
  readonly meaning: Readiness | null;
}
type Readiness = "missing" | "stale" | "ready";

function readiness(state: "missing" | "stale" | "ready" | "disabled"): Readiness | null {
  return state === "disabled" ? null : state;
}

/** The Mash server and its group, or why they can't be shown. */
export type ServerReport =
  | { readonly kind: "none" }
  | { readonly kind: "unreachable"; readonly address: string; readonly message: string }
  | {
      readonly kind: "reported";
      readonly address: string;
      readonly group: string;
      readonly build: string;
      /** The server's clock, in seconds since 1970. */
      readonly now: number;
      readonly restartNeeded: boolean;
      readonly machines: readonly ServerMachine[];
    };

function seconds(value: string | null | undefined): number | null {
  if (!value) return null;
  const parsed = Date.parse(value);
  return Number.isFinite(parsed) ? Math.floor(parsed / 1000) : null;
}

function standing(machine: SharedMachine): string {
  switch (machine.state) {
    case "configured":
      return "set in the server's configuration";
    case "waiting":
      return "waiting to join";
    case "expired":
      return "never joined";
    case "joined":
      return "joined";
    case "removed":
      return "removed";
  }
}

/** The server's report as the map and the switcher read it. */
export function serverReport(view: ServerView | undefined): ServerReport {
  if (!view?.server) return { kind: "none" };
  const status = view.status;
  if (!status)
    return {
      kind: "unreachable",
      address: view.server,
      message: view.problem?.message ?? "The Mash server didn't report its status.",
    };
  const machines = status.machines.map((machine): ServerMachine => {
    const publishedAt = seconds(machine.published?.last_synced_at);
    return {
      id: machine.node_id,
      standing: standing(machine),
      publishedAt,
      chats: machine.published?.chats ?? null,
      receiving: machine.receiving ?? null,
      stale: publishedAt !== null && status.now - publishedAt > STALE_AFTER_SECONDS,
      removed: machine.state === "removed",
      search: machine.search
        ? {
            words: readiness(machine.search.lexical) ?? "missing",
            meaning: readiness(machine.search.dense),
          }
        : null,
      lastSeenAt: machine.last_seen_at ?? null,
      os: machine.os ?? null,
    };
  });
  return {
    kind: "reported",
    address: view.server,
    group: status.group_id,
    build: status.build,
    now: status.now,
    restartNeeded: status.restart_needed,
    machines: machines.sort((a, b) => a.id.localeCompare(b.id)),
  };
}

/** "12m ago", "3h ago", "5 days ago". */
export function ago(then: number, now: number): string {
  const elapsed = Math.max(0, now - then);
  if (elapsed < 60) return "just now";
  if (elapsed < 3600) return `${Math.floor(elapsed / 60)}m ago`;
  if (elapsed < 86_400) return `${Math.floor(elapsed / 3600)}h ago`;
  const days = Math.floor(elapsed / 86_400);
  return `${days} day${days === 1 ? "" : "s"} ago`;
}

/** How a machine's publishing stands, in a few words for a map box or menu row. */
export function publishWords(machine: ServerMachine, now: number): string {
  if (machine.removed) return "removed from the group";
  if (machine.publishedAt !== null) return `uploaded ${ago(machine.publishedAt, now)}`;
  if (machine.receiving)
    return `first upload: ${machine.receiving.covered.toLocaleString()} of ${machine.receiving.total.toLocaleString()} chats`;
  return machine.standing === "joined" ? "nothing uploaded yet" : machine.standing;
}

/** "5 days old" for a stale machine, otherwise nothing. */
export function staleWords(machine: ServerMachine, now: number): string {
  if (!machine.stale || machine.publishedAt === null) return "";
  const days = Math.floor((now - machine.publishedAt) / 86_400);
  return `${days} day${days === 1 ? "" : "s"} old`;
}

/** One machine's report, when the server reported it. */
export function reported(report: ServerReport, id: string): ServerMachine | undefined {
  return report.kind === "reported"
    ? report.machines.find((machine) => machine.id === id)
    : undefined;
}

/** The server's search index as a whole: ready when every machine it reports
 * is ready; otherwise the machines it hasn't built (missing) or is still
 * catching up with (stale). Null when the server reports no machine's search
 * state, so the map keeps saying "not reported". */
export interface ServerSearch {
  readonly state: Readiness;
  /** The machines in that state, for "missing" and "stale". */
  readonly machines: readonly string[];
  readonly summary: string;
}

function worstOf(search: MachineSearch): Readiness {
  const states = [search.words, ...(search.meaning ? [search.meaning] : [])];
  return states.includes("missing") ? "missing" : states.includes("stale") ? "stale" : "ready";
}

function some(ids: readonly string[]): string {
  const [first, ...rest] = ids;
  return rest.length ? `${first} and ${rest.length} more` : (first ?? "");
}

export function serverSearch(report: ServerReport): ServerSearch | null {
  if (report.kind !== "reported") return null;
  const searched = report.machines.filter(
    (machine): machine is ServerMachine & { search: MachineSearch } =>
      machine.search !== null && !machine.removed,
  );
  if (!searched.length) return null;
  for (const state of ["missing", "stale"] as const) {
    const machines = searched
      .filter((machine) => worstOf(machine.search) === state)
      .map((machine) => machine.id);
    if (machines.length)
      return {
        state,
        machines,
        summary:
          state === "missing"
            ? `Not built for ${some(machines)} yet`
            : `Catching up with ${some(machines)}`,
      };
  }
  const count = searched.length;
  return {
    state: "ready",
    machines: [],
    summary: `Ready · ${count} machine${count === 1 ? "" : "s"}`,
  };
}
