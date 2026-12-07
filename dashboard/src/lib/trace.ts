// One chat's trace: its turns in order, the tool calls inside each, and where
// the time went. Everything here is arithmetic over what Mash stored. A tool
// call whose runtime was not measured has no duration: it is counted and
// placed, never given a length.
import type { CallRow, TurnBoundary, TurnRow } from "./traceQueries";

/** Back-to-back calls of one tool read as a loop from this many on. */
const LOOP_CALLS = 3;

type TraceRow =
  | { readonly kind: "call"; readonly call: CallRow }
  | { readonly kind: "loop"; readonly name: string; readonly calls: readonly CallRow[] };

export interface TraceTurn {
  readonly id: string;
  /** Its place in the chat, from 1. */
  readonly number: number;
  readonly boundary: TurnBoundary;
  /** The message that opens it; absent for tool activity outside any turn. */
  readonly messageId?: string;
  readonly role: string;
  readonly preview: string;
  readonly startMs?: number;
  /** From its first to its last recorded timestamp; absent when either is missing. */
  readonly durationMs?: number;
  readonly calls: readonly CallRow[];
  readonly rows: readonly TraceRow[];
  /** Measured tool runtime, never more than the turn itself lasted. */
  readonly toolMs: number;
  /** Calls with no measured runtime. */
  readonly unmeasured: number;
}

export interface TraceTotals {
  readonly calls: number;
  readonly unmeasured: number;
  /** First to last recorded timestamp of the chat's turns. */
  readonly spanMs?: number;
  /** Time inside turns; the rest of the span is between them. */
  readonly turnMs: number;
  readonly toolMs: number;
}

export interface ChatTrace {
  readonly turns: readonly TraceTurn[];
  readonly totals: TraceTotals;
  /** The longest turn, which the turns' bars are drawn against. */
  readonly longestMs: number;
}

function groupLoops(calls: readonly CallRow[]): TraceRow[] {
  const rows: TraceRow[] = [];
  for (let start = 0; start < calls.length; ) {
    const first = calls[start];
    if (!first) break;
    let end = start + 1;
    while (calls[end]?.name === first.name) end += 1;
    const run = calls.slice(start, end);
    if (run.length >= LOOP_CALLS) rows.push({ kind: "loop", name: first.name, calls: run });
    else rows.push(...run.map((call): TraceRow => ({ kind: "call", call })));
    start = end;
  }
  return rows;
}

type Timed = Pick<TurnRow, "startMs" | "endMs">;
function duration(turn: Timed): number | undefined {
  return turn.startMs !== undefined && turn.endMs !== undefined && turn.endMs >= turn.startMs
    ? turn.endMs - turn.startMs
    : undefined;
}

/** The sum of measured runtimes; unmeasured calls add nothing. */
export function measuredMs(calls: readonly CallRow[]): number {
  return calls.reduce((sum, call) => sum + (call.durationMs ?? 0), 0);
}

/**
 * When a turn's recorded activity ended: its last message, or a tool call
 * made after it, as far as the next turn's start. Turns hold only what was
 * said, so one that ends in tool calls would otherwise read as shorter than
 * the work recorded in it.
 */
function activeUntil(turn: Timed, own: readonly CallRow[], nextStart?: number): number | undefined {
  if (duration(turn) === undefined || turn.endMs === undefined) return turn.endMs;
  const active = own.reduce(
    (latest, call) =>
      call.startMs === undefined ? latest : Math.max(latest, call.startMs + (call.durationMs ?? 0)),
    turn.endMs,
  );
  return nextStart !== undefined && nextStart >= turn.endMs ? Math.min(active, nextStart) : active;
}

/**
 * Turns in order, each with the tool calls made from its opening message up
 * to the next turn's. Calls before the first turn, or in a chat with no
 * turns, are kept under a turn of their own so none is dropped. When the read
 * of calls stopped at its cap (`callsCut`), the turns after the last call
 * read are left out too: their calls were not read, not absent.
 */
export function buildTrace(
  turnRows: readonly TurnRow[],
  callRows: readonly CallRow[],
  callsCut = false,
): ChatTrace {
  const calls = [...callRows].sort((a, b) => a.ordinal - b.ordinal);
  const all = [...turnRows].sort((a, b) => a.ordinal - b.ordinal);
  const read = calls.at(-1)?.ordinal;
  const ordered = callsCut && read !== undefined ? all.filter((turn) => turn.ordinal <= read) : all;
  const first = ordered[0];
  const early = calls.filter((call) => !first || call.ordinal < first.ordinal);
  const turns: TraceTurn[] = [];
  const add = (
    row: Omit<TurnRow, "messageId" | "ordinal"> & { readonly messageId?: string },
    own: readonly CallRow[],
  ): void => {
    const lasted = duration(row);
    const measured = measuredMs(own);
    turns.push({
      id: row.id,
      number: turns.length + 1,
      boundary: row.boundary,
      ...(row.messageId === undefined ? {} : { messageId: row.messageId }),
      role: row.role,
      preview: row.preview,
      ...(row.startMs === undefined ? {} : { startMs: row.startMs }),
      ...(lasted === undefined ? {} : { durationMs: lasted }),
      calls: own,
      rows: groupLoops(own),
      toolMs: lasted === undefined ? measured : Math.min(measured, lasted),
      unmeasured: own.filter((call) => call.durationMs === undefined).length,
    });
  };
  if (early.length) add({ id: "outside", boundary: "orphan", role: "", preview: "" }, early);
  ordered.forEach((turn, index) => {
    const next = all[index + 1];
    const own = calls.filter(
      (call) =>
        call.ordinal >= turn.ordinal && call.ordinal < (next?.ordinal ?? Number.POSITIVE_INFINITY),
    );
    const { endMs: _, ...rest } = turn;
    const until = activeUntil(turn, own, next?.startMs);
    add(until === undefined ? rest : { ...rest, endMs: until }, own);
  });
  const timed = turns.flatMap((turn) =>
    turn.startMs === undefined || turn.durationMs === undefined
      ? []
      : [{ start: turn.startMs, end: turn.startMs + turn.durationMs }],
  );
  const span = timed.length
    ? Math.max(...timed.map((turn) => turn.end)) - Math.min(...timed.map((turn) => turn.start))
    : undefined;
  const turnMs = turns.reduce((sum, turn) => sum + (turn.durationMs ?? 0), 0);
  return {
    turns,
    totals: {
      calls: calls.length,
      unmeasured: calls.filter((call) => call.durationMs === undefined).length,
      ...(span === undefined ? {} : { spanMs: Math.max(span, turnMs) }),
      turnMs,
      toolMs: turns.reduce((sum, turn) => sum + turn.toolMs, 0),
    },
    longestMs: Math.max(0, ...turns.map((turn) => turn.durationMs ?? 0)),
  };
}

/** Where the chat's span went, as parts that add up to it. */
export interface TimeShares {
  readonly spanMs: number;
  /** Measured tool runtime: the part of the time that is accounted for. */
  readonly tools: number;
  /** The rest of the turns: the model, and tools nobody timed. */
  readonly rest: number;
  /** Between turns, when the chat waited for its next prompt. */
  readonly between: number;
  /** Measured tool runtime as a share of the time inside turns, 0 to 1. */
  readonly accounted: number;
}
export function timeShares(totals: TraceTotals): TimeShares | undefined {
  const span = totals.spanMs;
  if (span === undefined || span <= 0) return undefined;
  const tools = Math.min(totals.toolMs, totals.turnMs);
  return {
    spanMs: span,
    tools,
    rest: totals.turnMs - tools,
    between: span - totals.turnMs,
    accounted: totals.turnMs > 0 ? tools / totals.turnMs : 0,
  };
}

/** `840ms`, `1.5s`, `12s`, `3m 05s`, `1h 12m`. */
export function durationLabel(ms: number): string {
  if (ms < 999.5) return `${Math.round(ms)}ms`;
  if (ms < 9950) return `${(ms / 1000).toFixed(1)}s`;
  const seconds = Math.round(ms / 1000);
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  const two = (value: number): string => String(value).padStart(2, "0");
  if (minutes < 60) return `${minutes}m ${two(seconds % 60)}s`;
  return `${Math.floor(minutes / 60)}h ${two(minutes % 60)}m`;
}

/** `17%`; a share too small to round up still reads as present. */
export function shareLabel(share: number): string {
  const percent = share * 100;
  if (percent > 0 && percent < 1) return "<1%";
  return `${Math.round(percent)}%`;
}

/** A call's place on its turn's track, in percent of the turn's window. */
export type Placement =
  | { readonly kind: "bar"; readonly left: number; readonly width: number }
  /** Started at a known time, for an unknown length: a mark, never a bar. */
  | { readonly kind: "mark"; readonly left: number }
  | { readonly kind: "none" };

/** The window a turn's calls are drawn in: the turn, widened to hold them. */
export function turnWindow(
  turn: TraceTurn,
): { readonly start: number; readonly length: number } | undefined {
  const starts = turn.calls.flatMap((call) => (call.startMs === undefined ? [] : [call.startMs]));
  const start = Math.min(turn.startMs ?? Number.POSITIVE_INFINITY, ...starts);
  if (!Number.isFinite(start)) return undefined;
  const ends = turn.calls.flatMap((call) =>
    call.startMs === undefined ? [] : [call.startMs + (call.durationMs ?? 0)],
  );
  const end = Math.max(start + (turn.durationMs ?? 0), ...ends);
  return end > start ? { start, length: end - start } : undefined;
}

export function placeCall(call: CallRow, window: ReturnType<typeof turnWindow>): Placement {
  if (!window || call.startMs === undefined) return { kind: "none" };
  const left = Math.min(100, Math.max(0, ((call.startMs - window.start) / window.length) * 100));
  if (call.durationMs === undefined) return { kind: "mark", left };
  const width = Math.min(100 - left, (call.durationMs / window.length) * 100);
  return { kind: "bar", left, width };
}

/** Whether the provider's status says the call failed. */
export function failed(call: CallRow): boolean {
  return /fail|error|denied|timed?.?out|cancel/i.test(call.status ?? "");
}
