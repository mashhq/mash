// Other machines in the local services map come only from the history server report.
import type { ServerMachine, ServerReport } from "./serverStatus";
import { publishWords, reported } from "./serverStatus";
import type { ServiceState } from "./services.svelte";

/** A machine in the band. */
export interface Card {
  readonly id: string;
  /** The Mash server's report of it. */
  readonly reported: ServerMachine | undefined;
}

/** Server-reported machines other than this computer, ordered by name. */
export function bandCards(report: ServerReport, open: string): Card[] {
  const ids = new Set<string>();
  if (report.kind === "reported")
    for (const machine of report.machines) if (machine.id !== open) ids.add(machine.id);
  return [...ids]
    .sort((a, b) => a.localeCompare(b))
    .map((name) => ({
      id: name,
      reported: reported(report, name),
    }));
}

/**
 * What the band says after "Connected machines": which server they
 * share through. The band holds the machines and the server they publish to,
 * so it is named for the machines, and the server is named here and on its
 * own box.
 */
export function bandWords(report: ServerReport): string {
  if (report.kind === "reported") return `through the Mash server at ${report.address}`;
  return report.kind === "unreachable"
    ? "the Mash server didn't report its status"
    : "Mash server address not reported";
}

/** A box's colour class for a state; null is a place with no state of its own. */
export function tone(state: ServiceState | null): string {
  if (state === null) return "neutral";
  if (state === "healthy") return "ok";
  if (state === "failed") return "bad";
  if (state === "unknown") return "unknown";
  return "warn";
}

/** Only the history server can attest publication by another computer. */
export function publishes(card: Card): boolean {
  return !!card.reported && card.reported.publishedAt !== null && !card.reported.removed;
}

/** "publishes · 12m ago" for the open machine's own connection to the server. */
export function publishVerb(verb: string, own: ServerMachine | undefined, now: number): string {
  if (!own?.publishedAt) return verb;
  return `${verb} · ${publishWords(own, now).replace(/^uploaded /, "")}`;
}
