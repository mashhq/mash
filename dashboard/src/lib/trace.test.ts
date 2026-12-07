import { describe, expect, it } from "vitest";
import {
  buildTrace,
  callTotals,
  durationLabel,
  failed,
  placeCall,
  runtimeLabel,
  shareLabel,
  timeShares,
  turnWindow,
} from "./trace";
import type { CallRow, TurnRow } from "./traceQueries";

const turn = (ordinal: number, startMs?: number, endMs?: number, extra: Partial<TurnRow> = {}) =>
  ({
    id: `turn-${ordinal}`,
    boundary: "user_reply",
    messageId: `m${ordinal}`,
    ordinal,
    role: "user",
    preview: `prompt ${ordinal}`,
    ...(startMs === undefined ? {} : { startMs }),
    ...(endMs === undefined ? {} : { endMs }),
    ...extra,
  }) satisfies TurnRow;
const call = (ordinal: number, name: string, startMs?: number, durationMs?: number): CallRow => ({
  id: `call-${ordinal}`,
  name,
  messageId: `m${ordinal}`,
  ordinal,
  ...(startMs === undefined ? {} : { startMs }),
  ...(durationMs === undefined ? {} : { durationMs }),
});

/** A call whose time is an estimate from message times, not a measurement. */
const estimate = (
  ordinal: number,
  name: string,
  startMs: number,
  estimatedMs: number,
): CallRow => ({
  ...call(ordinal, name, startMs),
  estimatedMs,
});

describe("a chat's trace", () => {
  it("puts each tool call under the turn it was made in, in order", () => {
    const trace = buildTrace(
      [turn(10, 60_000, 90_000), turn(0, 0, 30_000)],
      [call(12, "Bash", 61_000, 4000), call(2, "Read", 1000, 500), call(4, "Edit", 5000)],
    );
    expect(trace.turns.map((entry) => [entry.number, entry.id, entry.calls.length])).toEqual([
      [1, "turn-0", 2],
      [2, "turn-10", 1],
    ]);
    expect(trace.turns[0]?.calls.map((entry) => entry.name)).toEqual(["Read", "Edit"]);
  });

  it("never gives an unmeasured call a duration", () => {
    const trace = buildTrace(
      [turn(0, 0, 30_000)],
      [call(2, "Read", 1000, 500), call(4, "Edit", 5000)],
    );
    const [only] = trace.turns;
    expect(only?.toolMs).toBe(500);
    expect(only?.unknown).toBe(1);
    expect(trace.totals).toMatchObject({
      calls: 2,
      estimated: 0,
      unknown: 1,
      toolMs: 500,
      estimatedMs: 0,
      turnMs: 30_000,
    });
    const window = turnWindow(only as NonNullable<typeof only>);
    expect(placeCall(call(4, "Edit", 5000), window)).toEqual({
      kind: "mark",
      left: (5000 / 30_000) * 100,
    });
    // With no start either, it is not drawn at all.
    expect(placeCall(call(4, "Edit"), window)).toEqual({ kind: "none" });
  });

  it("says what share of the time measured tools account for", () => {
    const trace = buildTrace(
      [turn(0, 0, 40_000), turn(10, 100_000, 160_000)],
      [call(2, "Bash", 1000, 10_000), call(12, "Bash", 101_000, 15_000), call(14, "Edit", 130_000)],
    );
    expect(timeShares(trace.totals)).toEqual({
      spanMs: 160_000,
      tools: 25_000,
      estimated: 0,
      rest: 75_000,
      between: 60_000,
      accounted: 0.25,
      estimatedShare: 0,
    });
  });

  it("keeps an estimate from message times apart from measured runtime", () => {
    const trace = buildTrace(
      [turn(0, 0, 100_000)],
      [call(2, "Bash", 1000, 10_000), estimate(4, "Read", 20_000, 30_000), call(6, "Edit", 60_000)],
    );
    const [only] = trace.turns;
    expect(only).toMatchObject({ toolMs: 10_000, estimatedMs: 30_000, unknown: 1 });
    expect(trace.totals).toMatchObject({
      calls: 3,
      estimated: 1,
      unknown: 1,
      toolMs: 10_000,
      estimatedMs: 30_000,
    });
    expect(timeShares(trace.totals)).toMatchObject({
      tools: 10_000,
      estimated: 30_000,
      rest: 60_000,
      accounted: 0.1,
      estimatedShare: 0.3,
    });
    // It is drawn as a bar of its own kind, never as a measured one.
    const window = turnWindow(only as NonNullable<typeof only>);
    expect(placeCall(estimate(4, "Read", 20_000, 30_000), window)).toEqual({
      kind: "bar",
      left: 20,
      width: 30,
      estimated: true,
    });
    expect(placeCall(call(2, "Bash", 1000, 10_000), window)).toMatchObject({ estimated: false });
  });

  it("counts overlapping estimates once and no more than the turn has left", () => {
    // Two calls made in one message share a start; a third follows them.
    const parallel = buildTrace(
      [turn(0, 0, 100_000)],
      [
        estimate(1, "Agent", 10_000, 40_000),
        estimate(2, "Agent", 10_000, 60_000),
        estimate(3, "Read", 80_000, 5000),
      ],
    );
    expect(parallel.turns[0]?.estimatedMs).toBe(65_000);
    // Row totals stay plain sums: each estimate is an upper bound of its own.
    expect(callTotals(parallel.turns[0]?.calls ?? []).estimatedMs).toBe(105_000);
    // Measured runtime keeps its place; the estimate fills only what is left.
    const full = buildTrace(
      [turn(0, 0, 10_000)],
      [call(1, "Bash", 0, 4000), estimate(2, "Read", 0, 10_000)],
    );
    expect(full.turns[0]).toMatchObject({ toolMs: 4000, estimatedMs: 6000 });
    expect(timeShares(full.totals)).toMatchObject({ tools: 4000, estimated: 6000, rest: 0 });
  });

  it("lasts a turn through an estimated call, as through a measured one", () => {
    const trace = buildTrace([turn(0, 0, 10_000)], [estimate(2, "Bash", 8000, 12_000)]);
    expect(trace.turns[0]?.durationMs).toBe(20_000);
    expect(trace.turns[0]?.estimatedMs).toBe(12_000);
  });

  it("totals a loop's measured and estimated calls separately", () => {
    const calls = [
      call(1, "Bash", 0, 10_000),
      estimate(2, "Bash", 20_000, 30_000),
      call(3, "Bash", 60_000, 5000),
      call(4, "Bash", 70_000),
    ];
    expect(callTotals(calls)).toEqual({
      measuredMs: 15_000,
      estimatedMs: 30_000,
      measured: 2,
      estimated: 1,
      unknown: 1,
    });
    expect(runtimeLabel(calls)).toBe("15s + up to 30s est. + 1 unknown");
    expect(runtimeLabel(calls.slice(1, 2))).toBe("up to 30s est.");
    expect(runtimeLabel(calls.slice(0, 1))).toBe("10s");
    expect(runtimeLabel(calls.slice(3))).toBe("unknown");
    expect(runtimeLabel([calls[0], calls[3]] as CallRow[])).toBe("10s + 1 unknown");
  });

  it("does not count more tool time than a turn lasted", () => {
    // Two calls that ran at once, each as long as the turn.
    const trace = buildTrace(
      [turn(0, 0, 10_000)],
      [call(1, "Agent", 0, 10_000), call(2, "Agent", 0, 10_000)],
    );
    expect(trace.turns[0]?.toolMs).toBe(10_000);
    expect(timeShares(trace.totals)?.accounted).toBe(1);
  });

  it("shows no shares when the turns carry no usable timestamps", () => {
    const trace = buildTrace([turn(0), turn(10, 500, 100)], [call(2, "Bash", undefined, 900)]);
    expect(trace.turns.map((entry) => entry.durationMs)).toEqual([undefined, undefined]);
    expect(timeShares(trace.totals)).toBeUndefined();
    expect(trace.totals.toolMs).toBe(900);
  });

  it("reads back-to-back calls of one tool as a loop from three on", () => {
    const names = ["Read", "Bash", "Bash", "Bash", "Edit", "Bash", "Bash"];
    const trace = buildTrace(
      [turn(0, 0, 100_000)],
      names.map((name, index) => call(index + 1, name, index * 1000, 100)),
    );
    expect(
      trace.turns[0]?.rows.map((row) =>
        row.kind === "loop" ? `${row.name}×${row.calls.length}` : row.call.name,
      ),
    ).toEqual(["Read", "Bash×3", "Edit", "Bash", "Bash"]);
  });

  it("keeps a branch turn's boundary and calls made before any turn", () => {
    const trace = buildTrace([turn(5, 0, 1000, { boundary: "branch" })], [call(1, "Bash", 0, 200)]);
    expect(trace.turns.map((entry) => [entry.id, entry.boundary, entry.messageId])).toEqual([
      ["outside", "orphan", undefined],
      ["turn-5", "branch", "m5"],
    ]);
    expect(trace.turns[0]?.calls).toHaveLength(1);
    expect(buildTrace([], []).turns).toEqual([]);
  });

  it("lasts a turn through tool calls made after its last message, up to the next turn", () => {
    // Turns hold only what was said: the first ends in tool calls, the second
    // is a prompt alone, and its last call is stamped after the third began.
    const trace = buildTrace(
      [turn(0, 0, 10_000), turn(10, 100_000, 100_000), turn(20, 130_000, 140_000)],
      [
        call(2, "Bash", 30_000, 5000),
        call(4, "Bash", 50_000),
        call(12, "Read", 110_000),
        call(14, "Bash", 128_000, 9000),
      ],
    );
    expect(trace.turns.map((entry) => entry.durationMs)).toEqual([50_000, 30_000, 10_000]);
    expect(trace.totals).toMatchObject({ turnMs: 90_000, spanMs: 140_000, toolMs: 14_000 });
    expect(timeShares(trace.totals)?.between).toBe(50_000);
  });

  it("leaves out the turns after a read of calls that was cut short", () => {
    const turns = [turn(0, 0, 1000), turn(10, 2000, 3000), turn(20, 4000, 5000)];
    const calls = [call(2, "Bash", 100, 50), call(12, "Bash", 2100, 50)];
    // The third turn's calls were not read: it is not shown as having none.
    const cut = buildTrace(turns, calls, true);
    expect(cut.turns.map((entry) => entry.id)).toEqual(["turn-0", "turn-10"]);
    expect(cut.totals.spanMs).toBe(3000);
    expect(buildTrace(turns, calls).turns).toHaveLength(3);
    expect(buildTrace(turns, [], true).turns).toHaveLength(3);
  });

  it("knows a chat of one moment from one with no timestamps", () => {
    expect(buildTrace([turn(0, 5000, 5000)], []).totals.spanMs).toBe(0);
    expect(buildTrace([turn(0)], []).totals.spanMs).toBeUndefined();
  });

  it("draws a measured call inside its turn's window", () => {
    const trace = buildTrace(
      [turn(0, 1000, 11_000)],
      [call(1, "Bash", 6000, 2500), call(2, "Bash", 10_000, 4000)],
    );
    const window = turnWindow(trace.turns[0] as NonNullable<(typeof trace.turns)[0]>);
    // The window widens to hold a call that ran past the turn's last message.
    expect(window).toEqual({ start: 1000, length: 13_000 });
    const placed = placeCall(call(1, "Bash", 6000, 2500), window);
    expect(placed.kind).toBe("bar");
    if (placed.kind === "bar") {
      expect(placed.left).toBeCloseTo((5000 / 13_000) * 100);
      expect(placed.width).toBeCloseTo((2500 / 13_000) * 100);
    }
  });
});

describe("trace labels", () => {
  it("writes durations at the precision they are read at", () => {
    expect([0, 840, 1500, 12_400, 59_600, 185_000, 239_700, 4_320_000].map(durationLabel)).toEqual([
      "0ms",
      "840ms",
      "1.5s",
      "12s",
      "1m 00s",
      "3m 05s",
      "4m 00s",
      "1h 12m",
    ]);
  });
  it("keeps a small share visible", () => {
    expect([0, 0.004, 0.166, 1].map(shareLabel)).toEqual(["0%", "<1%", "17%", "100%"]);
  });
  it("reads failure from the provider's status", () => {
    expect(failed({ ...call(1, "Bash"), status: "failed" })).toBe(true);
    expect(failed({ ...call(1, "Bash"), status: "completed" })).toBe(false);
    expect(failed(call(1, "Bash"))).toBe(false);
  });
});
