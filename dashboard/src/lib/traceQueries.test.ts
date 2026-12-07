import { describe, expect, it } from "vitest";
import { parseCalls, parseTurns, TRACE_ROWS, traceQueries } from "./traceQueries";
import type { Scalar, TraceAnswer } from "./traceRead";

function result(names: readonly string[], rows: readonly (readonly Scalar[])[]): TraceAnswer {
  return {
    columns: names.map((name) => ({ name })),
    rows,
    truncated: false,
  };
}

describe("a trace's reads", () => {
  it("asks for one chat on one machine, read-only and bounded", () => {
    const { turns, calls } = traceQueries("chat 1", "laptop");
    for (const query of [turns, calls]) {
      expect(query.nodes).toEqual(["laptop"]);
      expect(query.parameters).toEqual({ chat: "chat 1", node: "laptop" });
      expect(query.limits.max_rows).toBe(TRACE_ROWS);
      // The chat and machine are bound, never written into the statement.
      expect(query.sql).not.toContain("chat 1");
      expect(query.sql).toMatch(/^\/\* trace:(turns|calls) \*\/\n(WITH|SELECT)/);
      expect(query.sql).not.toMatch(/\b(insert|update|delete|drop|alter|copy)\b/i);
      // No chart is asked for, so the Python runtime is never involved.
      expect(Object.keys(query).sort()).toEqual(["limits", "nodes", "parameters", "sql"]);
    }
    expect(turns.sql).toContain("FROM turns t");
    // The call's message is joined by identity alone; see the note on the statement.
    expect(calls.sql).not.toContain("m.chat_id");
    // Only a measured runtime is read as a duration; a derived one is read
    // into a column of its own.
    expect(calls.sql).toContain(
      "WHEN t.duration_status = 'measured' THEN t.duration_ms::double precision END AS duration_ms",
    );
    expect(calls.sql).toContain(
      "WHEN t.duration_status = 'derived' THEN t.duration_ms::double precision END AS estimated_ms",
    );
  });

  it("reads turns by column name and leaves missing times absent", () => {
    const turns = parseTurns(
      result(
        [
          "ended_ms",
          "started_ms",
          "preview",
          "role",
          "ordinal",
          "message_id",
          "boundary",
          "turn_id",
        ],
        [
          [2000, 1000, "fix the tests", "user", 0, "m0", "start", "t0"],
          [null, null, null, "assistant", 7, "m7", "branch", "t7"],
          [1, 1, "", "user", 9, "m9", "something new", "t9"],
        ],
      ),
    );
    expect(turns[0]).toEqual({
      id: "t0",
      boundary: "start",
      messageId: "m0",
      ordinal: 0,
      role: "user",
      preview: "fix the tests",
      startMs: 1000,
      endMs: 2000,
    });
    expect(turns[1]).toEqual({
      id: "t7",
      boundary: "branch",
      messageId: "m7",
      ordinal: 7,
      role: "assistant",
      preview: "",
    });
    // A boundary this dashboard does not know reads as an ordinary start.
    expect(turns[2]?.boundary).toBe("start");
  });

  it("reads a measured runtime and an estimate as separate values", () => {
    const names = [
      "id",
      "tool_name",
      "tool_kind",
      "call_id",
      "status",
      "message_id",
      "ordinal",
      "started_ms",
      "duration_ms",
      "estimated_ms",
    ];
    const calls = parseCalls(
      result(names, [
        ["c1", "Bash", "commandExecution", "toolu_1", "completed", "m2", 2, 5000, 1250.5, null],
        ["c2", "Edit", null, null, null, "m4", 4, null, null, null],
        // Exact decimals cross the boundary as text.
        ["c3", "Read", null, "", "", "m6", 6, "7000", "12.5", null],
        ["c4", "Read", null, null, null, "m8", 8, -1, "not a number", -5],
        // An estimate from message times is its own value, never a duration.
        ["c5", "Grep", null, null, null, "m10", 10, 9000, null, "4200"],
        // A measured runtime is never joined by an estimate.
        ["c6", "Bash", null, null, null, "m12", 12, 9500, 300, 800],
      ]),
    );
    expect(calls[0]).toEqual({
      id: "c1",
      name: "Bash",
      callId: "toolu_1",
      status: "completed",
      messageId: "m2",
      ordinal: 2,
      startMs: 5000,
      durationMs: 1250.5,
    });
    expect(calls[1]).toEqual({ id: "c2", name: "Edit", messageId: "m4", ordinal: 4 });
    expect(calls[2]).toMatchObject({ startMs: 7000, durationMs: 12.5 });
    expect(calls[3]).toEqual({ id: "c4", name: "Read", messageId: "m8", ordinal: 8 });
    expect(calls[4]).toEqual({
      id: "c5",
      name: "Grep",
      messageId: "m10",
      ordinal: 10,
      startMs: 9000,
      estimatedMs: 4200,
    });
    expect(calls[5]).toMatchObject({ durationMs: 300 });
    expect(calls[5]).not.toHaveProperty("estimatedMs");
  });

  it("names a call by its kind where the agent records no tool name", () => {
    const names = [
      "id",
      "tool_name",
      "tool_kind",
      "call_id",
      "status",
      "message_id",
      "ordinal",
      "started_ms",
      "duration_ms",
      "estimated_ms",
    ];
    const calls = parseCalls(
      result(names, [
        ["c1", null, "commandExecution", null, null, "m1", 1, null, 0, null],
        ["c2", "", "fileChange", null, null, "m2", 2, null, null, null],
        ["c3", "search_docs", "mcpToolCall", null, null, "m3", 3, null, null, null],
        ["c4", null, null, null, null, "m4", 4, null, null, null],
      ]),
    );
    expect(calls.map((entry) => entry.name)).toEqual([
      "command execution",
      "file change",
      "search_docs",
      "Tool",
    ]);
    // A runtime measured as nothing is still a measurement.
    expect(calls[0]?.durationMs).toBe(0);
  });

  it("refuses an answer that is not a trace", () => {
    expect(() => parseTurns(result(["turn_id"], [["t0"]]))).toThrow(/boundary|message_id|trace/);
    expect(() =>
      parseCalls(
        result(
          [
            "id",
            "tool_name",
            "tool_kind",
            "call_id",
            "status",
            "message_id",
            "ordinal",
            "started_ms",
            "duration_ms",
            "estimated_ms",
          ],
          [[1, "Bash", null, null, null, "m", 0, null, null, null]],
        ),
      ),
    ).toThrow("invalid trace identity");
  });
});
