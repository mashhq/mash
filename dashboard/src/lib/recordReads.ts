// A record's read signal as its page says it: how often agents asked for it,
// when last and which agents, over what the service's usage log holds. No
// reads is told apart from no log: the service says whether it keeps one
// (`recording`) and since when its counts run (`since`).
import { agentInfo, agentNamed } from "./agents";
import type { Wire } from "./routes";

export interface RecordReads {
  /** Times an agent or a command asked for it. */
  readonly asked: number;
  /** Times Mash's plugin showed it to an agent unasked. */
  readonly injected: number;
  readonly lastAskedAt: number | null;
  /** The agents that asked, by the name the log has. */
  readonly agents: readonly string[];
  /** Whether the service keeps a usage log; null when it did not say. */
  readonly recording: boolean | null;
  /** The oldest read the log holds; null when it holds none. */
  readonly since: number | null;
}

export function parseReads(row: Wire["Reads"]): RecordReads {
  return {
    asked: row.asked,
    injected: row.injected,
    lastAskedAt: row.last_asked_at,
    agents: row.agents,
    recording: row.recording ?? null,
    since: row.since ?? null,
  };
}

const times = (count: number): string =>
  `${count.toLocaleString()} ${count === 1 ? "time" : "times"}`;
const named = (agent: string): string => {
  const known = agentNamed(agent);
  return known ? agentInfo(known).name : agent;
};
/** "A", "A and B", "A, B and C". */
function listed(names: readonly string[]): string {
  if (names.length < 2) return names.join("");
  return `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;
}

export interface ReadsLine {
  /** "asked", "never" (the log holds reads, none of this record), or "unknown" (no log to tell from). */
  readonly state: "asked" | "never" | "unknown";
  readonly text: string;
}

/** What the record's page says of its reads; `day` writes a date. */
export function readsLine(reads: RecordReads, day: (instant: number) => string): ReadsLine {
  const shown = reads.injected
    ? ` Mash's plugin showed it to an agent unasked ${times(reads.injected)}.`
    : "";
  const off =
    reads.recording === false ? " The usage log is off now, so nothing newer is counted." : "";
  if (reads.asked > 0) {
    const last = reads.lastAskedAt === null ? "" : `, last on ${day(reads.lastAskedAt)}`;
    const by = reads.agents.length ? `, by ${listed(reads.agents.map(named))}` : "";
    return {
      state: "asked",
      text: `Asked for ${times(reads.asked)}${last}${by}.${shown}${off}`,
    };
  }
  if (reads.since !== null)
    return {
      state: "never",
      text: `Never asked for since ${day(reads.since)}, the oldest read the usage log holds.${shown}${off}`,
    };
  if (reads.recording === false)
    return {
      state: "unknown",
      text: "Mash is not keeping a usage log on this server, so it cannot say whether agents ask for this.",
    };
  return {
    state: "unknown",
    text: "Not asked for yet: the usage log holds no read so far.",
  };
}

/** How a memory reached one chat, from that chat's reads: "given" at its start by Mash's plugin, "asked" for by its agent, or "both". */
export type Recalled = "given" | "asked" | "both";

export function recalledHow(reads: RecordReads): Recalled {
  if (reads.asked > 0) return reads.injected > 0 ? "both" : "asked";
  return "given";
}

/** What a chat's list of recalled memories says of one. */
export function recalledLine(reads: RecordReads): string {
  const asked = reads.asked === 1 ? "asked for" : `asked for ${times(reads.asked)}`;
  switch (recalledHow(reads)) {
    case "given":
      return "Given at the start";
    case "asked":
      return asked.charAt(0).toUpperCase() + asked.slice(1);
    case "both":
      return `Given at the start, then ${asked}`;
  }
}

/**
 * Whether a chat's recalled list must say since when the usage log holds
 * reads: it began after the chat did, or the chat's start is unknown.
 */
export function recalledSince(reads: RecordReads, started: number | undefined): number | null {
  if (reads.since === null) return null;
  return started === undefined || reads.since > started ? reads.since : null;
}
